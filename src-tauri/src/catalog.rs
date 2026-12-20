use schemars::JsonSchema;
use std::collections::HashSet;
use std::time::Duration;

use mysql_async::{prelude::Queryable, Row, Value};
use serde::{Deserialize, Serialize};

use crate::database;
use crate::issue::{Issue, IssueCode};
use crate::results::MAX_COLUMNS;
use crate::workspace::Workspace;
mod postgres;
pub(crate) mod sqlite;

mod copy_rows;
mod csv_import;
mod databases;
mod ddl;
mod indexes;
mod mutations;
mod reads;
mod row_changes;
mod row_keys;
mod schema;
mod table_actions;

pub use copy_rows::{copy_rows, CopyRows};
pub use csv_import::{preview_csv_import, CsvImport, ImportPreview, CSV_LIMIT};
pub use databases::{
    create_database, database_options, prepare_database, DatabaseOptions, NewDatabase,
};
pub use ddl::{DdlOutcome, DdlPreview};
pub use indexes::{apply_index, prepare_index, IndexEdit};
pub use mutations::{apply_table_changes, Mutation, StagedChange};
pub use reads::sqlite_table_query;
pub use reads::{
    duplicate_row_values, export_table_query, postgres_table_query, table_cell, table_page,
    CellDetail, PageInput, TablePage,
};
pub use row_keys::KeyValue;
pub use schema::{apply_schema, prepare_schema, SchemaEdit};
pub use table_actions::{apply_table_action, prepare_table_action, TableAction};

const METADATA_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_EDIT_BYTES: usize = 64 * 1024;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize, JsonSchema)]
pub struct TableRef {
    pub schema: String,
    pub name: String,
}

impl TableRef {
    fn sql_name(&self) -> String {
        format!("{}.{}", identifier(&self.schema), identifier(&self.name))
    }
}

pub(crate) fn identifier(value: &str) -> String {
    format!("`{}`", value.replace('`', "``"))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub name: String,
    pub kind: String,
    #[serde(skip)]
    binding_type: Option<String>,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: Option<String>,
    pub extra: String,
    pub collation: Option<String>,
    pub charset: Option<String>,
    pub comment: String,
    pub ordinal: u64,
    pub primary: bool,
    pub generated: bool,
}

impl Field {
    fn binary(&self) -> bool {
        matches!(
            self.data_type.as_str(),
            "binary"
                | "varbinary"
                | "tinyblob"
                | "blob"
                | "mediumblob"
                | "longblob"
                | "geometry"
                | "point"
                | "linestring"
                | "polygon"
                | "multipoint"
                | "multilinestring"
                | "multipolygon"
                | "geometrycollection"
                | "bit"
                | "bytea"
        )
    }

    fn editable(&self) -> bool {
        !self.primary && !self.generated && !self.binary()
    }

    fn bounded_value(&self, bytes: usize, single_store: bool) -> String {
        let name = identifier(&self.name);
        if self.binary() || (single_store && (self.charset.is_some() || self.data_type == "json")) {
            format!("LEFT(CAST({name} AS BINARY), {})", bytes + 1)
        } else if self.charset.is_some() || self.data_type == "json" {
            format!(
                "LEFT(CAST(CONVERT({name} USING utf8mb4) AS BINARY), {})",
                bytes + 1
            )
        } else {
            name
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexField {
    name: String,
    column: Option<String>,
    sequence: u64,
    unique: bool,
    kind: String,
    direction: Option<String>,
    prefix: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Structure {
    fields: Vec<Field>,
    indexes: Vec<IndexField>,
    ddl: String,
    engine: Option<String>,
    collation: Option<String>,
    kind: String,
    estimated: Option<u64>,
    writable: bool,
    foreign_keys: Vec<ForeignKey>,
}
impl Structure {
    pub(crate) fn insert_columns(&self) -> Vec<String> {
        self.fields
            .iter()
            .filter(|field| !field.generated)
            .map(|field| field.name.clone())
            .collect()
    }

    pub(crate) fn definition(&self) -> &str {
        &self.ddl
    }

    pub(crate) fn object_kind(&self) -> &str {
        &self.kind
    }

    pub(crate) fn view(&self) -> bool {
        matches!(self.kind.as_str(), "VIEW" | "MATERIALIZED VIEW")
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    name: String,
    column: String,
    position: u64,
    referenced_schema: String,
    referenced_table: String,
    referenced_column: String,
    on_delete: String,
    on_update: String,
}

type FieldRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    String,
    u64,
);
type IndexRow = (
    String,
    Option<String>,
    u64,
    u64,
    String,
    Option<String>,
    Option<u64>,
);
type TableInfo = (Option<String>, Option<String>, String, Option<u64>);

async fn describe(
    connection: &mut mysql_async::Conn,
    table: &TableRef,
    include_ddl: bool,
) -> Result<Structure, Issue> {
    let params = (&table.schema, &table.name);
    let Some((engine, collation, kind, estimated)): Option<TableInfo> = connection.exec_first(
        "SELECT ENGINE, TABLE_COLLATION, TABLE_TYPE, TABLE_ROWS FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?", params,
    ).await? else {
        return Err(IssueCode::ObjectUnavailable.into());
    };
    let raw: Vec<FieldRow> = connection.exec(
        "SELECT COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, \
         COLLATION_NAME, CHARACTER_SET_NAME, COLUMN_COMMENT, ORDINAL_POSITION \
         FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
        params,
    ).await?;
    if raw.len() > MAX_COLUMNS {
        return Err(IssueCode::ColumnLimit.into());
    }
    let raw_indexes: Vec<IndexRow> = connection.exec(
        "SELECT INDEX_NAME, COLUMN_NAME, SEQ_IN_INDEX, NON_UNIQUE, INDEX_TYPE, COLLATION, SUB_PART \
         FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
         ORDER BY INDEX_NAME, SEQ_IN_INDEX",
        params,
    ).await?;
    let indexes: Vec<_> = raw_indexes
        .into_iter()
        // SingleStore can report the shard routing entry under the primary index name.
        .filter(|(name, _, _, _, kind, _, _)| !(name == "PRIMARY" && kind == "SHARD"))
        .map(
            |(name, column, sequence, non_unique, kind, direction, prefix)| IndexField {
                name,
                column,
                sequence,
                unique: non_unique == 0,
                kind,
                direction,
                prefix,
            },
        )
        .collect();
    let primary: HashSet<_> = indexes
        .iter()
        .filter(|index| index.name == "PRIMARY")
        .filter_map(|index| index.column.as_deref())
        .collect();
    let fields = raw
        .into_iter()
        .map(
            |(
                name,
                kind,
                data_type,
                nullable,
                default_value,
                extra,
                collation,
                charset,
                comment,
                ordinal,
            )| {
                let generated = extra.contains("VIRTUAL GENERATED")
                    || extra.contains("STORED GENERATED")
                    || extra.contains("PERSISTENT GENERATED");
                let primary = primary.contains(name.as_str());
                Field {
                    name,
                    kind,
                    binding_type: None,
                    data_type,
                    nullable: nullable == "YES",
                    default_value,
                    extra,
                    collation,
                    charset,
                    comment,
                    ordinal,
                    primary,
                    generated,
                }
            },
        )
        .collect();
    let foreign_keys = if include_ddl {
        let rows: Vec<(String, String, u64, String, String, String, String, String)> = connection.exec(
            "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.ORDINAL_POSITION, k.REFERENCED_TABLE_SCHEMA, \
             k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, r.DELETE_RULE, r.UPDATE_RULE \
             FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
             ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND r.TABLE_NAME = k.TABLE_NAME \
             WHERE k.TABLE_SCHEMA = ? AND k.TABLE_NAME = ? ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION", params,
        ).await?;
        rows.into_iter()
            .map(
                |(
                    name,
                    column,
                    position,
                    referenced_schema,
                    referenced_table,
                    referenced_column,
                    on_delete,
                    on_update,
                )| ForeignKey {
                    name,
                    column,
                    position,
                    referenced_schema,
                    referenced_table,
                    referenced_column,
                    on_delete,
                    on_update,
                },
            )
            .collect()
    } else {
        Vec::new()
    };
    let ddl = if include_ddl {
        connection
            .query_first::<Row, _>(format!("SHOW CREATE TABLE {}", table.sql_name()))
            .await?
            .and_then(|row| row.get::<String, _>(1))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let writable = engine.as_deref().is_some_and(|name| {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "innodb" | "memsql" | "singlestore"
        )
    }) && kind == "BASE TABLE";
    Ok(Structure {
        fields,
        indexes,
        ddl,
        engine,
        collation,
        kind,
        estimated,
        writable,
        foreign_keys,
    })
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Asc,
    Desc,
}

fn field<'a>(fields: &'a [Field], name: &str) -> Result<&'a Field, Issue> {
    fields
        .iter()
        .find(|field| field.name == name)
        .ok_or_else(|| IssueCode::ObjectUnavailable.into())
}

fn exact_cell(value: &Value) -> Option<Option<String>> {
    match value {
        Value::NULL => Some(None),
        Value::Bytes(bytes) if bytes.len() <= crate::results::MAX_CELL_BYTES => {
            std::str::from_utf8(bytes)
                .ok()
                .map(|value| Some(value.into()))
        }
        Value::Bytes(_) => None,
        Value::Int(n) => Some(Some(n.to_string())),
        Value::UInt(n) => Some(Some(n.to_string())),
        Value::Float(n) => Some(Some(n.to_string())),
        Value::Double(n) => Some(Some(n.to_string())),
        other => Some(Some(other.as_sql(true).trim_matches('\'').into())),
    }
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct Routine {
    pub schema: String,
    pub name: String,
    pub kind: RoutineKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oid: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum RoutineKind {
    Function,
    Procedure,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineDefinition {
    sql: String,
}

pub async fn table_structure(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
) -> Result<Structure, Issue> {
    if state.engine(session_id)? == database::DatabaseEngine::Sqlite {
        return state
            .sqlite_options(session_id)?
            .read(move |conn| sqlite::describe(conn, &table, true))
            .await;
    }
    if state.engine(session_id)? == database::DatabaseEngine::Postgres {
        let conn = state.open_postgres(session_id).await?;
        return tokio::time::timeout(
            METADATA_TIMEOUT,
            postgres::describe(&conn.client, &table, true),
        )
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, describe(&mut conn, &table, true))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn routine_definition(
    state: &Workspace,
    session_id: u64,
    routine: Routine,
) -> Result<RoutineDefinition, Issue> {
    if state.engine(session_id)? == database::DatabaseEngine::Postgres {
        let conn = state.open_postgres(session_id).await?;
        return tokio::time::timeout(
            METADATA_TIMEOUT,
            postgres::routine_definition(&conn.client, routine),
        )
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    let mut conn = database::open(state.options(session_id)?).await?;
    let kind = match routine.kind {
        RoutineKind::Function => "FUNCTION",
        RoutineKind::Procedure => "PROCEDURE",
    };
    let name = format!(
        "{}.{}",
        identifier(&routine.schema),
        identifier(&routine.name)
    );
    let row: Option<Row> = conn
        .query_first(format!("SHOW CREATE {kind} {name}"))
        .await?;
    let sql = row
        .and_then(|row| row.get_opt::<Option<String>, _>(2))
        .and_then(Result::ok)
        .flatten()
        .ok_or(IssueCode::DefinitionUnavailable)?;
    Ok(RoutineDefinition { sql })
}
