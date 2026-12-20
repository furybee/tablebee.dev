use std::time::Instant;

use mysql_async::prelude::Queryable;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::{
    database::{sqlite, DatabaseEngine},
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

use super::{table_structure, DdlOutcome, DdlPreview, Structure, TableRef};

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum TableAction {
    Clone { name: String, data: bool },
    Truncate,
    Drop,
}

fn qualified(table: &TableRef, engine: DatabaseEngine) -> String {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::SingleStore => table.sql_name(),
        DatabaseEngine::Postgres => super::postgres::table_name(table),
        DatabaseEngine::Sqlite => format!(
            "{}.{}",
            sqlite::identifier(&table.schema),
            sqlite::identifier(&table.name)
        ),
    }
}

fn valid_name(name: &str, engine: DatabaseEngine) -> bool {
    !name.trim().is_empty()
        && !name.chars().any(char::is_control)
        && match engine {
            DatabaseEngine::Postgres => name.len() <= 63,
            DatabaseEngine::Mysql | DatabaseEngine::SingleStore => name.chars().count() <= 64,
            DatabaseEngine::Sqlite => name.len() <= 1024,
        }
}

fn action_sql(
    table: &TableRef,
    edit: &TableAction,
    engine: DatabaseEngine,
    kind: &str,
) -> Result<String, Issue> {
    if !valid_name(&table.name, engine) || !valid_name(&table.schema, engine) {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    let source = qualified(table, engine);
    let sql = match edit {
        TableAction::Drop => {
            let object = match kind {
                "BASE TABLE" => "TABLE",
                "VIEW" => "VIEW",
                "MATERIALIZED VIEW" => "MATERIALIZED VIEW",
                "FOREIGN TABLE" => "FOREIGN TABLE",
                _ => return Err(IssueCode::InvalidSchemaEdit.into()),
            };
            format!("DROP {object} {source}")
        }
        TableAction::Truncate if kind == "BASE TABLE" => match engine {
            DatabaseEngine::Sqlite => format!("DELETE FROM {source}"),
            _ => format!("TRUNCATE TABLE {source}"),
        },
        TableAction::Clone { name, data } if kind == "BASE TABLE" => {
            if !valid_name(name, engine) || name == &table.name {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            let target = qualified(
                &TableRef {
                    schema: table.schema.clone(),
                    name: name.clone(),
                },
                engine,
            );
            let filter = if *data { "" } else { " WHERE 1 = 0" };
            format!("CREATE TABLE {target} AS SELECT * FROM {source}{filter}")
        }
        _ => return Err(IssueCode::InvalidSchemaEdit.into()),
    };
    Ok(sql)
}

fn preview(
    table: &TableRef,
    edit: &TableAction,
    engine: DatabaseEngine,
    structure: Structure,
) -> Result<DdlPreview, Issue> {
    let sql = action_sql(table, edit, engine, &structure.kind)?;
    let fingerprint = serde_json::to_string(&(
        structure.kind,
        structure.engine,
        structure.collation,
        structure.fields,
        structure.indexes,
        structure.foreign_keys,
    ))
    .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
    Ok(DdlPreview { sql, fingerprint })
}

pub async fn prepare_table_action(
    state: &Workspace,
    session: u64,
    table: TableRef,
    edit: &TableAction,
) -> Result<DdlPreview, Issue> {
    let _operation = state.begin_write(session)?;
    let engine = state.engine(session)?;
    let structure = table_structure(state, session, table.clone()).await?;
    preview(&table, edit, engine, structure)
}

pub async fn apply_table_action(
    state: &Workspace,
    session: u64,
    table: TableRef,
    edit: &TableAction,
    reviewed: &DdlPreview,
) -> Result<DdlOutcome, Issue> {
    let _operation = state.begin_write(session)?;
    let engine = state.engine(session)?;
    let structure = table_structure(state, session, table.clone()).await?;
    let plan = preview(&table, edit, engine, structure)?;
    if &plan != reviewed {
        return Err(IssueCode::ChangeConflict.into());
    }
    let started = Instant::now();
    let issue = match engine {
        DatabaseEngine::Mysql | DatabaseEngine::SingleStore => state
            .open_active(session)
            .await?
            .query_drop(&plan.sql)
            .await
            .err()
            .map(Issue::from),
        DatabaseEngine::Postgres => state
            .open_postgres(session)
            .await?
            .client
            .batch_execute(&plan.sql)
            .await
            .err()
            .map(Issue::from),
        DatabaseEngine::Sqlite => {
            let sql = plan.sql.clone();
            state
                .sqlite_options(session)?
                .write(move |connection| {
                    connection.execute(&sql, [])?;
                    Ok(())
                })
                .await
                .err()
        }
    };
    Ok(DdlOutcome {
        sql: plan.sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
        issue,
    })
}
