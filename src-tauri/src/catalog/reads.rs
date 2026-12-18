use std::collections::HashMap;
use std::time::Instant;

use futures_util::StreamExt;
use mysql_async::{prelude::Queryable, Opts, Params, Row, Value};
use serde::Serialize;

use super::row_keys::{key_parameters, primary_columns, KeyValue};
use super::{describe, exact_cell, field, TableRef, MAX_EDIT_BYTES, METADATA_TIMEOUT};
use crate::database::{self, ColumnInfo};
use crate::issue::{Issue, IssueCode};
use crate::workspace::Workspace;

mod postgres;
mod selection;
mod sqlite;
pub use postgres::statement as postgres_table_query;
pub use sqlite::statement as sqlite_table_query;

#[cfg(test)]
mod tests;

pub use selection::PageInput;
use selection::{table_selection, TableSelection};

const MAX_PAGE: u16 = 250;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    columns: Vec<ColumnInfo>,
    rows: Vec<Vec<Option<String>>>,
    keys: Vec<Option<Vec<KeyValue>>>,
    editable: Vec<Vec<bool>>,
    row_offset: u64,
    has_next: bool,
    clipped: bool,
    sql: String,
    elapsed_ms: u64,
}

pub async fn table_page(
    state: &Workspace,
    session_id: u64,
    request: PageInput,
) -> Result<TablePage, Issue> {
    if state.engine(session_id)? == database::DatabaseEngine::Sqlite {
        return state
            .sqlite_options(session_id)?
            .read(move |conn| sqlite::page(conn, request))
            .await;
    }
    if state.engine(session_id)? == database::DatabaseEngine::Postgres {
        let conn = state.open_postgres(session_id).await?;
        return tokio::time::timeout(METADATA_TIMEOUT, postgres::page(&conn.client, request))
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    read_data(state.options(session_id)?, request).await
}

pub async fn export_table_query(
    conn: &mut mysql_async::Conn,
    request: &PageInput,
) -> Result<(String, Params), Issue> {
    let structure = describe(conn, &request.table, false).await?;
    let TableSelection { sql, params, .. } = table_selection(&structure, request, false)?;
    Ok((sql, Params::Positional(params)))
}

async fn read_data(options: Opts, request: PageInput) -> Result<TablePage, Issue> {
    if request.per_page == 0 || request.per_page > MAX_PAGE || request.filters.len() > 50 {
        return Err(IssueCode::InvalidPage.into());
    }

    let started = Instant::now();
    let mut conn = database::open(options).await?;
    let structure = describe(&mut conn, &request.table, false).await?;
    let TableSelection {
        columns: selected,
        includes_primary_key,
        mut sql,
        mut params,
    } = table_selection(&structure, &request, true)?;
    let offset = u64::from(request.page) * u64::from(request.per_page);
    sql.push_str(" LIMIT ? OFFSET ?");
    params.push(Value::UInt(u64::from(request.per_page) + 1));
    params.push(Value::UInt(offset));

    let mut result = conn.exec_iter(&sql, Params::Positional(params)).await?;
    let Some(mut stream) = result.stream::<Row>().await? else {
        return Err(IssueCode::ObjectUnavailable.into());
    };
    let column_metadata = stream.columns();
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    let mut editable = Vec::new();
    let mut clipped = false;
    let mut has_next = false;
    while let Some(row) = stream.next().await {
        let row = row?;
        if rows.len() == usize::from(request.per_page) {
            has_next = true;
            break;
        }
        let pk = (structure.writable && includes_primary_key)
            .then(|| {
                (selected.len()..row.len())
                    .map(|index| row.as_ref(index).and_then(KeyValue::from_mysql))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        let originals: Vec<_> = selected
            .iter()
            .enumerate()
            .map(|(index, field)| {
                if pk.is_none() || !field.editable() {
                    return None;
                }
                row.as_ref(index).and_then(exact_cell)
            })
            .collect();
        let (mut preview, shortened) = database::preview_row(row, &column_metadata);
        let editable_cells = originals
            .into_iter()
            .zip(&preview)
            .map(|(original, shown)| original.is_some_and(|value| &value == shown))
            .collect();
        preview.truncate(selected.len());
        rows.push(preview);
        keys.push(pk);
        editable.push(editable_cells);
        clipped |= shortened;
    }
    drop(stream);
    result.drop_result().await?;
    Ok(TablePage {
        columns: selected
            .iter()
            .map(|field| ColumnInfo {
                name: field.name.clone(),
                kind: field.kind.clone(),
            })
            .collect(),
        rows,
        keys,
        editable,
        row_offset: offset,
        has_next,
        clipped,
        sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

#[derive(Serialize)]
pub struct CellDetail {
    pub(super) value: Option<String>,
    pub(super) clipped: bool,
}

impl CellDetail {
    pub(super) fn from_text(mut value: Option<String>) -> Self {
        let clipped = value.as_mut().is_some_and(|text| {
            let end = text.floor_char_boundary(text.len().min(1024 * 1024));
            let clipped = end < text.len();
            text.truncate(end);
            clipped
        });
        Self { value, clipped }
    }
}

pub async fn duplicate_row_values(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    key: Vec<KeyValue>,
) -> Result<HashMap<String, Option<String>>, Issue> {
    let engine = state.engine(session_id)?;
    match engine {
        database::DatabaseEngine::Sqlite => {
            return state
                .sqlite_options(session_id)?
                .read(move |conn| super::row_changes::duplicate_sqlite(conn, &table, &key))
                .await
        }
        database::DatabaseEngine::Postgres => {
            let connection = state.open_postgres(session_id).await?;
            return tokio::time::timeout(
                METADATA_TIMEOUT,
                super::row_changes::duplicate_postgres(&connection.client, &table, &key),
            )
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
        }
        _ => {}
    }
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, async {
        let structure = describe(&mut conn, &table, false).await?;
        if !structure.writable {
            return Err(IssueCode::ReadOnlyTable.into());
        }
        let primary: Vec<_> = primary_columns(&structure).collect();
        let (predicate, parameters) = key_parameters(&key, &primary)?;
        let fields: Vec<_> = structure
            .fields
            .iter()
            .filter(|field| field.editable() && !field.extra.contains("auto_increment"))
            .collect();
        let projection = if fields.is_empty() {
            "1".into()
        } else {
            fields
                .iter()
                .map(|field| {
                    field.bounded_value(
                        MAX_EDIT_BYTES,
                        engine == database::DatabaseEngine::SingleStore,
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let row: Row = conn
            .exec_first(
                format!(
                    "SELECT {projection} FROM {} WHERE {predicate} LIMIT 1",
                    table.sql_name()
                ),
                Params::Positional(parameters),
            )
            .await?
            .ok_or(IssueCode::ChangeConflict)?;
        fields
            .iter()
            .zip(row.unwrap())
            .map(|(field, value)| {
                let invalid = || Issue::detail(IssueCode::InvalidChangeValue, &field.name);
                let value = match value {
                    Value::Bytes(bytes) if bytes.len() <= MAX_EDIT_BYTES => {
                        Some(String::from_utf8(bytes).map_err(|_| invalid())?)
                    }
                    Value::Bytes(_) => return Err(invalid()),
                    value => exact_cell(&value).ok_or_else(invalid)?,
                };
                Ok((field.name.clone(), value))
            })
            .collect()
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn table_cell(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    column: String,
    key: Vec<KeyValue>,
) -> Result<CellDetail, Issue> {
    let engine = state.engine(session_id)?;
    match engine {
        database::DatabaseEngine::Sqlite => {
            return state
                .sqlite_options(session_id)?
                .read(move |conn| super::row_changes::cell_sqlite(conn, &table, &column, &key))
                .await
        }
        database::DatabaseEngine::Postgres => {
            let connection = state.open_postgres(session_id).await?;
            return tokio::time::timeout(
                METADATA_TIMEOUT,
                super::row_changes::cell_postgres(&connection.client, &table, &column, &key),
            )
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
        }
        _ => {}
    }
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, async {
        let structure = describe(&mut conn, &table, false).await?;
        let column = field(&structure.fields, &column)?;
        let primary: Vec<_> = primary_columns(&structure).collect();
        let (predicate, parameters) = key_parameters(&key, &primary)?;
        let limit = if column.binary() {
            128 * 1024
        } else {
            1024 * 1024
        };
        let query = format!(
            "SELECT {} FROM {} WHERE {predicate} LIMIT 1",
            column.bounded_value(limit, engine == database::DatabaseEngine::SingleStore),
            table.sql_name()
        );
        let row: Row = conn
            .exec_first(query, Params::Positional(parameters))
            .await?
            .ok_or(IssueCode::ChangeConflict)?;
        let value = row
            .unwrap()
            .into_iter()
            .next()
            .ok_or(IssueCode::ObjectUnavailable)?;
        Ok(match value {
            Value::NULL => CellDetail {
                value: None,
                clipped: false,
            },
            Value::Bytes(bytes) if column.binary() => {
                let shown = bytes.len().min(limit);
                let mut value = String::with_capacity(shown * 2 + 2);
                value.push_str("0x");
                for byte in &bytes[..shown] {
                    use std::fmt::Write;
                    let _ = write!(&mut value, "{byte:02x}");
                }
                CellDetail {
                    value: Some(value),
                    clipped: shown < bytes.len(),
                }
            }
            Value::Bytes(bytes) => {
                let mut end = bytes.len().min(limit);
                while end < bytes.len() && end > 0 && bytes[end] & 0b1100_0000 == 0b1000_0000 {
                    end -= 1;
                }
                CellDetail {
                    value: Some(String::from_utf8_lossy(&bytes[..end]).into_owned()),
                    clipped: end < bytes.len(),
                }
            }
            value => CellDetail {
                value: Some(value.as_sql(true).trim_matches('\'').to_owned()),
                clipped: false,
            },
        })
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}
