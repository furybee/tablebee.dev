use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use mysql_async::{prelude::Queryable, Opts, Params, Row, TxOpts, Value};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::row_keys::{key_parameters, primary_columns, KeyValue};
use super::{describe, exact_cell, field, identifier, Field, TableRef, MAX_EDIT_BYTES};
use crate::database;
use crate::issue::{Issue, IssueCode};
use crate::workspace::Workspace;

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub(super) enum Change {
    Update {
        key: Vec<KeyValue>,
        column: String,
        previous: Option<String>,
        value: Option<String>,
    },
    Delete {
        key: Vec<KeyValue>,
    },
    Insert {
        values: HashMap<String, Option<String>>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mutation {
    pub statements: Vec<String>,
    pub elapsed_ms: u64,
}

pub(super) fn validate_value(meta: &Field, value: &Option<String>) -> Result<(), Issue> {
    if meta.generated
        || meta.binary()
        || value
            .as_ref()
            .is_some_and(|text| text.len() > MAX_EDIT_BYTES)
        || (value.is_none() && !meta.nullable)
    {
        return Err(Issue::detail(IssueCode::InvalidChangeValue, &meta.name));
    }
    Ok(())
}

fn input_value(meta: &Field, value: &Option<String>) -> Result<Value, Issue> {
    validate_value(meta, value)?;
    // A bound text parameter lets MySQL convert values using the target type.
    Ok(value
        .as_ref()
        .map_or(Value::NULL, |text| Value::from(text.as_str())))
}

#[derive(Deserialize, JsonSchema, Serialize)]
pub struct StagedChange {
    pub(super) table: TableRef,
    pub(super) change: Change,
}

pub async fn apply_table_changes(
    state: &Workspace,
    session_id: u64,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    use database::DatabaseEngine::*;
    let _operation = state.begin_write(session_id)?;
    if changes.is_empty() || changes.len() > 500 {
        return Err(IssueCode::InvalidChange.into());
    }
    match state.engine(session_id)? {
        Postgres => {
            super::row_changes::apply_postgres(state.open_postgres(session_id).await?, changes)
                .await
        }
        Sqlite => {
            state
                .sqlite_options(session_id)?
                .write(move |conn| super::row_changes::apply_sqlite(conn, changes))
                .await
        }
        Mysql | SingleStore => {
            apply_set_for_engine(
                state.options(session_id)?,
                changes,
                state.engine(session_id)?,
            )
            .await
        }
    }
}

pub(super) async fn apply_set(
    options: Opts,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    apply_set_for_engine(options, changes, database::DatabaseEngine::Mysql).await
}

async fn apply_set_for_engine(
    options: Opts,
    changes: Vec<StagedChange>,
    engine: database::DatabaseEngine,
) -> Result<Mutation, Issue> {
    if changes.is_empty() || changes.len() > 500 {
        return Err(IssueCode::InvalidChange.into());
    }
    let started = Instant::now();
    let mut conn = database::open(options).await?;
    let mut structures = BTreeMap::new();
    for change in &changes {
        if let std::collections::btree_map::Entry::Vacant(slot) =
            structures.entry(change.table.clone())
        {
            let structure = describe(&mut conn, &change.table, false).await?;
            if !structure.writable {
                return Err(IssueCode::ReadOnlyTable.into());
            }
            slot.insert(structure);
        }
    }
    if engine == database::DatabaseEngine::Mysql {
        conn.query_drop(
            "SET SESSION sql_mode = IF(FIND_IN_SET('STRICT_ALL_TABLES', @@SESSION.sql_mode), \
         @@SESSION.sql_mode, CONCAT_WS(',', NULLIF(@@SESSION.sql_mode, ''), 'STRICT_ALL_TABLES'))",
        )
        .await?;
    }
    if engine == database::DatabaseEngine::SingleStore {
        conn.query_drop("SET SESSION sql_mode = 'STRICT_ALL_TABLES'")
            .await?;
    }
    let mut tx = conn.start_transaction(TxOpts::default()).await?;

    let applied = async {
        // Acquire metadata locks in a stable order before verifying engines and keys.
        // Changes are then applied in the order they were staged.
        for (table, structure) in &structures {
            let name = table.sql_name();
            tx.query_drop(format!("SELECT 1 FROM {name} LIMIT 0")).await?;
            let engine: Option<Option<String>> = tx.exec_first(
                "SELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                (&table.schema, &table.name),
            ).await?;
            if engine.flatten() != structure.engine {
                return Err(IssueCode::ReadOnlyTable.into());
            }
            let current_key: Vec<String> = tx.exec(
                "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND CONSTRAINT_NAME = 'PRIMARY' ORDER BY ORDINAL_POSITION",
                (&table.schema, &table.name),
            ).await?;
            if current_key.iter().map(String::as_str).ne(primary_columns(structure)) {
                return Err(IssueCode::ChangeConflict.into());
            }
        }
        let mut statements = Vec::new();
        for StagedChange { table, change } in changes {
            let name = table.sql_name();
            let structure = structures.get(&table).ok_or(IssueCode::ObjectUnavailable)?;
            let primary = primary_columns(structure).collect::<Vec<_>>();
            let (sql, params, check_count) = match change {
                Change::Update {
                    key,
                    column,
                    previous,
                    value,
                } => {
                    let meta = field(&structure.fields, &column)?;
                    if !meta.editable() {
                        return Err(IssueCode::InvalidChange.into());
                    }
                    let (predicate, mut bound) = key_parameters(&key, &primary)?;
                    let column = identifier(&column);
                    let current: Option<Row> = tx
                        .exec_first(
                            format!("SELECT {column} FROM {name} WHERE {predicate} FOR UPDATE"),
                            Params::Positional(bound.clone()),
                        )
                        .await?;
                    if current
                        .as_ref()
                        .and_then(|row| row.as_ref(0))
                        .and_then(exact_cell)
                        != Some(previous)
                    {
                        return Err(IssueCode::ChangeConflict.into());
                    }
                    bound.insert(0, input_value(meta, &value)?);
                    (
                        format!("UPDATE {name} SET {column} = ? WHERE {predicate}"),
                        bound,
                        false,
                    )
                }
                Change::Delete { key } => {
                    let (predicate, bound) = key_parameters(&key, &primary)?;
                    (format!("DELETE FROM {name} WHERE {predicate}"), bound, true)
                }
                Change::Insert { values } => {
                    let mut columns = Vec::with_capacity(values.len());
                    let mut bound = Vec::with_capacity(values.len());
                    for (column, value) in values {
                        let meta = field(&structure.fields, &column)?;
                        columns.push(identifier(&column));
                        bound.push(input_value(meta, &value)?);
                    }
                    let placeholders = vec!["?"; columns.len()].join(", ");
                    (
                        format!(
                            "INSERT INTO {name} ({}) VALUES ({placeholders})",
                            columns.join(", ")
                        ),
                        bound,
                        true,
                    )
                }
            };
            tx.exec_drop(&sql, Params::Positional(params)).await?;
            if tx.affected_rows() > 1 || (check_count && tx.affected_rows() != 1) {
                return Err(IssueCode::ChangeConflict.into());
            }
            statements.push(sql);
        }
        Ok(statements)
    }
    .await;

    match applied {
        Ok(statements) => {
            tx.commit().await?;
            Ok(Mutation {
                statements,
                elapsed_ms: started.elapsed().as_millis() as u64,
            })
        }
        Err(error) => {
            tx.rollback().await?;
            Err(error)
        }
    }
}
