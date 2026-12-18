use std::collections::HashSet;

use mysql_async::prelude::Queryable;
use schemars::JsonSchema;
use serde::Deserialize;

use super::ddl::{DdlOutcome, DdlPreview};
use super::{describe, field, identifier, Field, TableRef, METADATA_TIMEOUT};
use crate::database;
use crate::issue::{Issue, IssueCode};
use crate::results::MAX_COLUMNS;
use crate::workspace::Workspace;

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ColumnDefault {
    None,
    Null,
    Literal { value: String },
    CurrentTimestamp,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInput {
    name: String,
    data_type: String,
    nullable: bool,
    default: ColumnDefault,
    #[serde(default)]
    auto_increment: bool,
    #[serde(default)]
    comment: String,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceAction {
    Restrict,
    Cascade,
    SetNull,
    NoAction,
}

impl ReferenceAction {
    fn sql(self) -> &'static str {
        match self {
            Self::Restrict => "RESTRICT",
            Self::Cascade => "CASCADE",
            Self::SetNull => "SET NULL",
            Self::NoAction => "NO ACTION",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SchemaEdit {
    CreateTable {
        columns: Vec<ColumnInput>,
        primary: Vec<String>,
    },
    AddColumn {
        column: ColumnInput,
    },
    ModifyColumn {
        original: String,
        column: ColumnInput,
    },
    DropColumn {
        name: String,
    },
    AddForeignKey {
        name: String,
        columns: Vec<String>,
        referenced_table: TableRef,
        referenced_columns: Vec<String>,
        on_delete: ReferenceAction,
        on_update: ReferenceAction,
    },
    DropForeignKey {
        name: String,
    },
}

fn ddl_type(value: &str) -> Option<String> {
    let source = value.trim().to_ascii_uppercase();
    let (definition, unsigned) = source
        .strip_suffix(" UNSIGNED")
        .map_or((source.as_str(), false), |value| (value, true));
    let (kind, args) = if let Some((kind, args)) = definition.split_once('(') {
        (kind.trim(), args.strip_suffix(')')?)
    } else {
        (definition, "")
    };
    let numbers = if args.is_empty() {
        Vec::new()
    } else {
        args.split(',')
            .map(|value| {
                let value = value.trim();
                (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
                    .then(|| value.parse::<u16>().ok())
                    .flatten()
            })
            .collect::<Option<Vec<_>>>()?
    };
    let integer = matches!(
        kind,
        "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" | "INTEGER" | "BIGINT"
    );
    let (min_args, max_args) = match kind {
        "VARCHAR" | "VARBINARY" => (1, 1),
        "CHAR" | "BINARY" | "BIT" | "DATETIME" | "TIMESTAMP" | "TIME" => (0, 1),
        "DECIMAL" | "NUMERIC" | "FLOAT" | "DOUBLE" => (0, 2),
        "TEXT" | "TINYTEXT" | "MEDIUMTEXT" | "LONGTEXT" | "BLOB" | "TINYBLOB" | "MEDIUMBLOB"
        | "LONGBLOB" | "JSON" | "BOOLEAN" | "BOOL" | "DATE" | "YEAR" | "GEOMETRY" | "POINT" => {
            (0, 0)
        }
        _ if integer => (0, 1),
        _ => return None,
    };
    if numbers.len() < min_args
        || numbers.len() > max_args
        || (unsigned && !integer && !matches!(kind, "DECIMAL" | "NUMERIC" | "FLOAT" | "DOUBLE"))
    {
        return None;
    }
    let parameters = (!numbers.is_empty())
        .then(|| {
            format!(
                "({})",
                numbers
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .unwrap_or_default();
    Some(format!(
        "{kind}{parameters}{}",
        if unsigned { " UNSIGNED" } else { "" }
    ))
}

fn ddl_name(value: &str) -> Result<String, Issue> {
    if value.trim().is_empty() || value.chars().count() > 64 || value.chars().any(char::is_control)
    {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    Ok(identifier(value))
}

fn ddl_literal(value: &str, no_backslash: bool) -> String {
    let escaped = if no_backslash {
        value.to_owned()
    } else {
        value.replace('\\', "\\\\").replace('\0', "\\0")
    };
    format!("'{}'", escaped.replace('\'', "''"))
}

fn ddl_column(
    column: &ColumnInput,
    original: Option<&Field>,
    no_backslash: bool,
) -> Result<String, Issue> {
    let name = ddl_name(&column.name)?;
    let kind = ddl_type(&column.data_type)
        .ok_or_else(|| Issue::detail(IssueCode::InvalidSchemaEdit, &column.name))?;
    let text = kind.starts_with("VARCHAR") || kind.starts_with("CHAR") || kind.contains("TEXT");
    let mut sql = format!("{name} {kind}");
    if let Some(field) = original {
        // Preserve attributes the form does not edit. Expressions and storage
        // engine-specific extras remain editable through the SQL workspace.
        if field.generated
            || field
                .extra
                .to_ascii_lowercase()
                .split_whitespace()
                .any(|token| {
                    !["auto_increment", "default_generated", "on", "update"].contains(&token)
                        && !token.starts_with("current_timestamp")
                })
        {
            return Err(Issue::detail(IssueCode::InvalidSchemaEdit, &field.name));
        }
        if text {
            if let Some(charset) = &field.charset {
                sql.push_str(&format!(" CHARACTER SET {}", identifier(charset)));
            }
            if let Some(collation) = &field.collation {
                sql.push_str(&format!(" COLLATE {}", identifier(collation)));
            }
        }
    }
    sql.push_str(if column.nullable {
        " NULL"
    } else {
        " NOT NULL"
    });
    match &column.default {
        ColumnDefault::None => {}
        ColumnDefault::Null if column.nullable => sql.push_str(" DEFAULT NULL"),
        ColumnDefault::Literal { value } if value.len() <= 65536 && !value.contains('\0') => {
            sql.push_str(&format!(" DEFAULT {}", ddl_literal(value, no_backslash)))
        }
        ColumnDefault::CurrentTimestamp
            if kind.starts_with("TIMESTAMP") || kind.starts_with("DATETIME") =>
        {
            sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
            if let Some((_, precision)) = kind.split_once('(') {
                sql.push('(');
                sql.push_str(precision);
            }
        }
        _ => return Err(Issue::detail(IssueCode::InvalidSchemaEdit, &column.name)),
    }
    if column.auto_increment {
        sql.push_str(" AUTO_INCREMENT");
    }
    if let Some(field) = original {
        let extra = field.extra.to_ascii_uppercase();
        if let Some((_, expression)) = extra.split_once("ON UPDATE ") {
            let value = expression.split_whitespace().next().unwrap_or("");
            if value == "CURRENT_TIMESTAMP"
                || value
                    .strip_prefix("CURRENT_TIMESTAMP(")
                    .and_then(|value| value.strip_suffix(')'))
                    .is_some_and(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
            {
                sql.push_str(" ON UPDATE ");
                sql.push_str(value);
            }
        }
    }
    if !column.comment.is_empty() {
        sql.push_str(&format!(
            " COMMENT {}",
            ddl_literal(&column.comment, no_backslash)
        ));
    }
    Ok(sql)
}

fn ddl_columns(names: &[String], fields: &[Field]) -> Result<String, Issue> {
    let mut seen = HashSet::new();
    if names.is_empty()
        || names
            .iter()
            .any(|name| !seen.insert(name) || !fields.iter().any(|field| field.name == *name))
    {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    Ok(names
        .iter()
        .map(|name| identifier(name))
        .collect::<Vec<_>>()
        .join(", "))
}

async fn inspect_schema_edit(
    conn: &mut mysql_async::Conn,
    table: &TableRef,
    edit: &SchemaEdit,
) -> Result<DdlPreview, Issue> {
    ddl_name(&table.schema)?;
    ddl_name(&table.name)?;
    let no_backslash = crate::query_tools::no_backslash(conn).await?;
    if let SchemaEdit::CreateTable { columns, primary } = edit {
        let present: Option<u8> = conn
            .exec_first(
                "SELECT 1 FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                (&table.schema, &table.name),
            )
            .await?;
        let mut names = HashSet::new();
        if present.is_some()
            || columns.is_empty()
            || columns.len() > MAX_COLUMNS
            || columns
                .iter()
                .any(|column| !names.insert(column.name.to_ascii_lowercase()))
        {
            return Err(IssueCode::InvalidSchemaEdit.into());
        }
        let mut definitions = columns
            .iter()
            .map(|column| ddl_column(column, None, no_backslash))
            .collect::<Result<Vec<_>, _>>()?;
        if !primary.is_empty() {
            let mut used = HashSet::new();
            if primary.iter().any(|name| {
                !used.insert(name)
                    || !columns
                        .iter()
                        .any(|column| column.name == *name && !column.nullable)
            }) {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            definitions.push(format!(
                "PRIMARY KEY ({})",
                primary
                    .iter()
                    .map(|name| identifier(name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        return Ok(DdlPreview {
            sql: format!(
                "CREATE TABLE {} (\n  {}\n) ENGINE=InnoDB",
                table.sql_name(),
                definitions.join(",\n  ")
            ),
            fingerprint: String::new(),
        });
    }

    let structure = describe(conn, table, true).await?;
    if structure.kind != "BASE TABLE" {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    let (clause, fingerprint) = match edit {
        SchemaEdit::AddColumn { column } => {
            if structure
                .fields
                .iter()
                .any(|field| field.name.eq_ignore_ascii_case(&column.name))
            {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            (
                format!("ADD COLUMN {}", ddl_column(column, None, no_backslash)?),
                String::new(),
            )
        }
        SchemaEdit::ModifyColumn { original, column } => {
            let field = field(&structure.fields, original)?;
            let prefix = if column.name == *original {
                "MODIFY COLUMN".to_owned()
            } else {
                format!("CHANGE COLUMN {}", identifier(original))
            };
            (
                format!(
                    "{prefix} {}",
                    ddl_column(column, Some(field), no_backslash)?
                ),
                serde_json::to_string(field).unwrap_or_default(),
            )
        }
        SchemaEdit::DropColumn { name } => {
            let field = field(&structure.fields, name)?;
            (
                format!("DROP COLUMN {}", identifier(name)),
                serde_json::to_string(field).unwrap_or_default(),
            )
        }
        SchemaEdit::AddForeignKey {
            name,
            columns,
            referenced_table,
            referenced_columns,
            on_delete,
            on_update,
        } => {
            if columns.len() != referenced_columns.len()
                || structure
                    .foreign_keys
                    .iter()
                    .any(|fk| fk.name.eq_ignore_ascii_case(name))
            {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            let definition = describe(conn, referenced_table, false).await?;
            let local = ddl_columns(columns, &structure.fields)?;
            let remote = ddl_columns(referenced_columns, &definition.fields)?;
            (format!("ADD CONSTRAINT {} FOREIGN KEY ({local}) REFERENCES {} ({remote}) ON DELETE {} ON UPDATE {}",
                ddl_name(name)?, referenced_table.sql_name(), on_delete.sql(), on_update.sql()), String::new())
        }
        SchemaEdit::DropForeignKey { name } => {
            let matching: Vec<_> = structure
                .foreign_keys
                .iter()
                .filter(|fk| fk.name == *name)
                .collect();
            if matching.is_empty() {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            (
                format!("DROP FOREIGN KEY {}", identifier(name)),
                serde_json::to_string(&matching).unwrap_or_default(),
            )
        }
        SchemaEdit::CreateTable { .. } => unreachable!(),
    };
    Ok(DdlPreview {
        sql: format!("ALTER TABLE {} {clause}", table.sql_name()),
        fingerprint,
    })
}

pub async fn prepare_schema(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &SchemaEdit,
) -> Result<DdlPreview, Issue> {
    state.require_mysql(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(
        METADATA_TIMEOUT,
        inspect_schema_edit(&mut conn, &table, edit),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn apply_schema(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &SchemaEdit,
    reviewed: &DdlPreview,
) -> Result<DdlOutcome, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    let preview = tokio::time::timeout(
        METADATA_TIMEOUT,
        inspect_schema_edit(&mut conn, &table, edit),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    preview
        .apply_reviewed(reviewed, &mut conn, IssueCode::ChangeConflict)
        .await
}
