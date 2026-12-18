use mysql_async::{prelude::Queryable, Params, Row};
use schemars::JsonSchema;
use serde::Deserialize;

use super::row_keys::{key_parameters, primary_columns};
use super::{
    describe, postgres,
    row_changes::{pg_binding, pg_predicate, sqlite_predicate},
    sqlite, KeyValue, Structure, TableRef, METADATA_TIMEOUT,
};
use crate::{
    database::DatabaseEngine,
    issue::{Issue, IssueCode},
    transfer::{identifier, Cell, ClipboardRows, RowFormat},
    workspace::Workspace,
};

#[derive(Deserialize, JsonSchema)]
pub struct CopyRows {
    pub table: TableRef,
    pub keys: Vec<Vec<KeyValue>>,
    pub format: RowFormat,
}

fn selected(structure: &Structure, format: RowFormat) -> Result<Vec<String>, Issue> {
    let names: Vec<_> = structure
        .fields
        .iter()
        .filter(|field| !matches!(format, RowFormat::Insert) || !field.generated)
        .map(|field| field.name.clone())
        .collect();
    if names.is_empty() || (matches!(format, RowFormat::Insert) && structure.kind == "VIEW") {
        return Err(IssueCode::ExportUnavailable.into());
    }
    Ok(names)
}

fn projection(names: &[String], engine: DatabaseEngine) -> String {
    names
        .iter()
        .map(|name| {
            let name = identifier(name, engine);
            if engine == DatabaseEngine::Postgres {
                format!("{name}::text")
            } else {
                name
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub async fn copy_rows(state: &Workspace, session: u64, input: CopyRows) -> Result<String, Issue> {
    if input.keys.is_empty() || input.keys.len() > 100 {
        return Err(IssueCode::TransferLimit.into());
    }
    let engine = state.engine(session)?;
    let CopyRows {
        table,
        keys,
        format,
    } = input;
    tokio::time::timeout(METADATA_TIMEOUT, async {
        match engine {
            DatabaseEngine::Sqlite => {
                state
                    .sqlite_options(session)?
                    .read(move |conn| {
                        let structure = sqlite::describe(conn, &table, false)?;
                        let names = selected(&structure, format)?;
                        let columns = projection(&names, engine);
                        let mut out = ClipboardRows::new(&table, names.clone(), engine, format)?;
                        for key in keys {
                            let mut values = Vec::new();
                            let where_sql = sqlite_predicate(&structure, &key, &mut values)?;
                            let mut statement = conn.prepare(&format!(
                                "SELECT {columns} FROM {} WHERE {where_sql} LIMIT 1",
                                table.sqlite_name()
                            ))?;
                            let mut rows = statement.query(rusqlite::params_from_iter(values))?;
                            let row = rows.next()?.ok_or(IssueCode::ChangeConflict)?;
                            let cells = (0..names.len())
                                .map(|index| row.get_ref(index).map(Cell::sqlite))
                                .collect::<Result<Vec<_>, _>>()?;
                            out.push(&cells)?;
                        }
                        out.finish()
                    })
                    .await
            }
            DatabaseEngine::Postgres => {
                let conn = state.open_postgres(session).await?;
                let structure = postgres::describe(&conn.client, &table, false).await?;
                let names = selected(&structure, format)?;
                let columns = projection(&names, engine);
                let mut out = ClipboardRows::new(&table, names, engine, format)?;
                for key in keys {
                    let mut values = Vec::new();
                    let where_sql = pg_predicate(&structure, &key, &mut values)?;
                    let sql = format!(
                        "SELECT {columns} FROM {} WHERE {where_sql} LIMIT 1",
                        postgres::table_name(&table)
                    );
                    let row = conn
                        .client
                        .query_opt(&sql, &pg_binding(&values))
                        .await?
                        .ok_or(IssueCode::ChangeConflict)?;
                    let cells = (0..row.len())
                        .map(|index| {
                            row.try_get::<_, Option<&str>>(index)
                                .map(|value| value.map_or(Cell::Null, Cell::Text))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    out.push(&cells)?;
                }
                out.finish()
            }
            _ => {
                let mut conn = state.open_active(session).await?;
                let structure = describe(&mut conn, &table, false).await?;
                let primary: Vec<_> = primary_columns(&structure).collect();
                let names = selected(&structure, format)?;
                let columns = projection(&names, engine);
                let mut out = ClipboardRows::new(&table, names, engine, format)?;
                for key in keys {
                    let (where_sql, params) = key_parameters(&key, &primary)?;
                    let sql = format!(
                        "SELECT {columns} FROM {} WHERE {where_sql} LIMIT 1",
                        table.sql_name()
                    );
                    let row: Row = conn
                        .exec_first(sql, Params::Positional(params))
                        .await?
                        .ok_or(IssueCode::ChangeConflict)?;
                    let columns = row.columns_ref();
                    let cells = columns
                        .iter()
                        .enumerate()
                        .map(|(index, column)| {
                            Cell::mysql(row.as_ref(index).expect("untouched row"), column)
                        })
                        .collect::<Vec<_>>();
                    out.push(&cells)?;
                }
                out.finish()
            }
        }
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}
