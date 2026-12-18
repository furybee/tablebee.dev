use std::collections::HashSet;

use schemars::JsonSchema;
use serde::Deserialize;

use super::ddl::{DdlOutcome, DdlPreview};
use super::{describe, identifier, Direction, Structure, TableRef, METADATA_TIMEOUT};
use crate::database;
use crate::issue::{Issue, IssueCode};
use crate::workspace::Workspace;

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IndexKind {
    Index,
    Unique,
    Fulltext,
    Spatial,
}

#[derive(Deserialize, JsonSchema)]
pub struct IndexPart {
    column: String,
    direction: Option<Direction>,
    prefix: Option<u16>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum IndexEdit {
    Create {
        name: String,
        kind: IndexKind,
        parts: Vec<IndexPart>,
    },
    Rename {
        name: String,
        target: String,
    },
    Drop {
        name: String,
    },
}

fn valid_index_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 64
        && !name.eq_ignore_ascii_case("PRIMARY")
        && !name.chars().any(char::is_control)
}

fn index_parts(
    structure: &Structure,
    kind: IndexKind,
    parts: &[IndexPart],
) -> Result<String, Issue> {
    if parts.is_empty() || (matches!(kind, IndexKind::Spatial) && parts.len() != 1) {
        return Err(IssueCode::InvalidIndex.into());
    }
    let mut used = HashSet::new();
    parts
        .iter()
        .map(|part| {
            let field = structure
                .fields
                .iter()
                .find(|field| field.name == part.column)
                .ok_or_else(|| Issue::detail(IssueCode::InvalidIndexColumn, &part.column))?;
            let data = field.data_type.as_str();
            let text = matches!(
                data,
                "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext"
            );
            let binary = matches!(
                data,
                "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob"
            );
            let geometry = matches!(
                data,
                "geometry"
                    | "point"
                    | "linestring"
                    | "polygon"
                    | "multipoint"
                    | "multilinestring"
                    | "multipolygon"
                    | "geometrycollection"
            );
            let valid = match kind {
                IndexKind::Fulltext => text && part.prefix.is_none() && part.direction.is_none(),
                IndexKind::Spatial => {
                    geometry && !field.nullable && part.prefix.is_none() && part.direction.is_none()
                }
                _ => part
                    .prefix
                    .is_none_or(|length| length > 0 && (text || binary)),
            };
            if !valid || !used.insert(&part.column) {
                return Err(Issue::detail(IssueCode::InvalidIndexColumn, &part.column));
            }
            let mut sql = identifier(&part.column);
            if let Some(prefix) = part.prefix {
                sql.push_str(&format!("({prefix})"));
            }
            if let Some(direction) = &part.direction {
                sql.push_str(match direction {
                    Direction::Asc => " ASC",
                    Direction::Desc => " DESC",
                });
            }
            Ok(sql)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join(", "))
}

fn index_preview(
    structure: &Structure,
    table: &TableRef,
    edit: &IndexEdit,
) -> Result<DdlPreview, Issue> {
    if structure.kind != "BASE TABLE" {
        return Err(IssueCode::InvalidIndex.into());
    }
    let find = |name: &str| {
        structure
            .indexes
            .iter()
            .filter(|index| index.name.eq_ignore_ascii_case(name))
            .collect::<Vec<_>>()
    };
    let table = table.sql_name();
    let (sql, existing) = match edit {
        IndexEdit::Create { name, kind, parts } => {
            if !valid_index_name(name) {
                return Err(IssueCode::InvalidIndex.into());
            }
            if !find(name).is_empty() {
                return Err(Issue::detail(IssueCode::IndexExists, name));
            }
            let kind_sql = match kind {
                IndexKind::Index => "",
                IndexKind::Unique => "UNIQUE ",
                IndexKind::Fulltext => "FULLTEXT ",
                IndexKind::Spatial => "SPATIAL ",
            };
            let parts = index_parts(structure, *kind, parts)?;
            (
                format!(
                    "CREATE {kind_sql}INDEX {} ON {table} ({parts})",
                    identifier(name)
                ),
                vec![],
            )
        }
        IndexEdit::Rename { name, target } => {
            if !valid_index_name(name)
                || !valid_index_name(target)
                || name.eq_ignore_ascii_case(target)
            {
                return Err(IssueCode::InvalidIndex.into());
            }
            if !find(target).is_empty() {
                return Err(Issue::detail(IssueCode::IndexExists, target));
            }
            let existing = find(name);
            if existing.is_empty() {
                return Err(IssueCode::IndexChanged.into());
            }
            (
                format!(
                    "ALTER TABLE {table} RENAME INDEX {} TO {}",
                    identifier(name),
                    identifier(target)
                ),
                existing,
            )
        }
        IndexEdit::Drop { name } => {
            if !valid_index_name(name) {
                return Err(IssueCode::InvalidIndex.into());
            }
            let existing = find(name);
            if existing.is_empty() {
                return Err(IssueCode::IndexChanged.into());
            }
            (
                format!("DROP INDEX {} ON {table}", identifier(name)),
                existing,
            )
        }
    };
    let fingerprint = serde_json::to_string(&existing)
        .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
    Ok(DdlPreview { sql, fingerprint })
}

async fn inspect_index(
    conn: &mut mysql_async::Conn,
    table: &TableRef,
    edit: &IndexEdit,
) -> Result<DdlPreview, Issue> {
    let structure = tokio::time::timeout(METADATA_TIMEOUT, describe(conn, table, false))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
    index_preview(&structure, table, edit)
}

pub async fn prepare_index(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &IndexEdit,
) -> Result<DdlPreview, Issue> {
    state.require_mysql(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    inspect_index(&mut conn, &table, edit).await
}

pub async fn apply_index(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &IndexEdit,
    reviewed: &DdlPreview,
) -> Result<DdlOutcome, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    let preview = inspect_index(&mut conn, &table, edit).await?;
    preview
        .apply_reviewed(reviewed, &mut conn, IssueCode::IndexChanged)
        .await
}
