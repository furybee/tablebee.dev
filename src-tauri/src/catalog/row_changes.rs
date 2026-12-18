use std::{
    collections::{BTreeMap, HashMap},
    time::Instant,
};

use rusqlite::{
    params_from_iter,
    types::{Value, ValueRef},
    Connection, TransactionBehavior,
};
use tokio_postgres::{types::ToSql, Client};

use super::{
    field,
    mutations::{validate_value, Change, Mutation, StagedChange},
    postgres,
    reads::CellDetail,
    sqlite, Field, KeyValue, Structure, TableRef, MAX_EDIT_BYTES,
};
use crate::{
    database::{postgres::identifier as pg_ident, sqlite::identifier as sqlite_ident},
    issue::{Issue, IssueCode},
};

const MAX_KEY_BYTES: usize = 4096;

pub(super) fn postgres_key(value: Option<&str>) -> Option<KeyValue> {
    let value = value.filter(|value| value.len() <= MAX_KEY_BYTES)?;
    Some(KeyValue::Text(value.into()))
}

pub(super) fn sqlite_key(value: ValueRef<'_>) -> Option<KeyValue> {
    match value {
        ValueRef::Null => None,
        ValueRef::Integer(value) => Some(KeyValue::Int(value.to_string())),
        ValueRef::Real(value) if value.is_finite() => Some(KeyValue::Double(value)),
        ValueRef::Text(value) => postgres_key(std::str::from_utf8(value).ok()),
        ValueRef::Blob(value) if value.len() <= MAX_KEY_BYTES => {
            Some(KeyValue::Bytes(value.to_vec()))
        }
        _ => None,
    }
}

fn primary<'a>(structure: &'a Structure, key: &[KeyValue]) -> Result<Vec<&'a Field>, Issue> {
    let fields = structure
        .fields
        .iter()
        .filter(|field| field.primary)
        .collect::<Vec<_>>();
    if fields.is_empty() || fields.len() != key.len() {
        return Err(IssueCode::MissingPrimaryKey.into());
    }
    Ok(fields)
}

fn editable(structure: &Structure, name: &str, value: &Option<String>) -> Result<(), Issue> {
    let column = field(&structure.fields, name)?;
    if !column.editable() {
        return Err(IssueCode::InvalidChange.into());
    }
    validate_value(column, value)
}

fn pg_value(values: &mut Vec<Option<String>>, value: Option<String>) -> String {
    values.push(value);
    format!("${}::text", values.len())
}

pub(super) fn pg_predicate(
    structure: &Structure,
    key: &[KeyValue],
    values: &mut Vec<Option<String>>,
) -> Result<String, Issue> {
    primary(structure, key)?
        .iter()
        .zip(key)
        .map(|(field, value)| {
            let KeyValue::Text(value) = value else {
                return Err(IssueCode::InvalidChange.into());
            };
            if value.len() > MAX_KEY_BYTES {
                return Err(IssueCode::InvalidChange.into());
            }
            let parameter = pg_value(values, Some(value.clone()));
            Ok(format!(
                "{} = ({parameter})::{}",
                pg_ident(&field.name),
                field.binding_type.as_deref().unwrap_or(&field.kind)
            ))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|conditions| conditions.join(" AND "))
}

pub(super) fn pg_binding(values: &[Option<String>]) -> Vec<&(dyn ToSql + Sync)> {
    values
        .iter()
        .map(|value| value as &(dyn ToSql + Sync))
        .collect()
}

pub(super) fn sqlite_predicate(
    structure: &Structure,
    key: &[KeyValue],
    values: &mut Vec<Value>,
) -> Result<String, Issue> {
    primary(structure, key)?
        .iter()
        .zip(key)
        .map(|(field, value)| {
            let value = match value {
                KeyValue::Text(value) if value.len() <= MAX_KEY_BYTES => Value::Text(value.clone()),
                KeyValue::Int(value) => {
                    Value::Integer(value.parse().map_err(|_| IssueCode::InvalidChange)?)
                }
                KeyValue::Double(value) if value.is_finite() => Value::Real(*value),
                KeyValue::Bytes(value) if value.len() <= MAX_KEY_BYTES => {
                    Value::Blob(value.clone())
                }
                _ => return Err(IssueCode::InvalidChange.into()),
            };
            values.push(value);
            Ok(format!("{} = ?", sqlite_ident(&field.name)))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|conditions| conditions.join(" AND "))
}

fn sqlite_value(value: Option<String>) -> Value {
    value.map_or(Value::Null, Value::Text)
}

pub(super) async fn apply_postgres(
    mut connection: crate::database::postgres::Connection,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    let started = Instant::now();
    let tx = connection.client.transaction().await?;
    tx.batch_execute("SET LOCAL statement_timeout = '12s'; SET LOCAL lock_timeout = '4s'")
        .await?;
    let mut structures = BTreeMap::new();
    for change in &changes {
        structures.entry(change.table.clone()).or_insert(None);
    }
    for (table, slot) in &mut structures {
        let name = postgres::table_name(table);
        tx.batch_execute(&format!("LOCK TABLE {name} IN ACCESS SHARE MODE"))
            .await?;
        let structure = postgres::describe(&tx, table, false).await?;
        if !structure.writable {
            return Err(IssueCode::ReadOnlyTable.into());
        }
        *slot = Some(structure);
    }
    let mut statements = Vec::with_capacity(changes.len());
    for StagedChange { table, change } in changes {
        let structure = structures[&table]
            .as_ref()
            .ok_or(IssueCode::ObjectUnavailable)?;
        let name = postgres::table_name(&table);
        let mut values = Vec::new();
        let sql = match change {
            Change::Update {
                key,
                column,
                previous,
                value,
            } => {
                editable(structure, &column, &value)?;
                let meta = field(&structure.fields, &column)?;
                let kind = meta.binding_type.as_deref().unwrap_or(&meta.kind);
                let column = pg_ident(&column);
                let value = pg_value(&mut values, value);
                let predicate = pg_predicate(structure, &key, &mut values)?;
                let previous = pg_value(&mut values, previous);
                format!("UPDATE {name} SET {column} = ({value})::{kind} WHERE {predicate}
                         AND ({column}::text COLLATE pg_catalog.\"C\") IS NOT DISTINCT FROM {previous}")
            }
            Change::Delete { key } => {
                let predicate = pg_predicate(structure, &key, &mut values)?;
                format!("DELETE FROM {name} WHERE {predicate}")
            }
            Change::Insert { values: input } => {
                let mut columns = Vec::new();
                let mut placeholders = Vec::new();
                for (column, value) in input {
                    let meta = field(&structure.fields, &column)?;
                    validate_value(meta, &value)?;
                    columns.push(pg_ident(&column));
                    placeholders.push(format!(
                        "({})::{}",
                        pg_value(&mut values, value),
                        meta.binding_type.as_deref().unwrap_or(&meta.kind)
                    ));
                }
                insert_sql(&name, &columns, &placeholders.join(", "))
            }
        };
        if tx.execute(&sql, &pg_binding(&values)).await? != 1 {
            return Err(IssueCode::ChangeConflict.into());
        }
        statements.push(sql);
    }
    tx.commit().await?;
    Ok(Mutation {
        statements,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn insert_sql(name: &str, columns: &[String], placeholders: &str) -> String {
    if columns.is_empty() {
        format!("INSERT INTO {name} DEFAULT VALUES")
    } else {
        format!(
            "INSERT INTO {name} ({}) VALUES ({placeholders})",
            columns.join(", ")
        )
    }
}

pub(super) fn apply_sqlite(
    conn: &mut Connection,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    let started = Instant::now();
    // Reserve the writer before checking row values so no other connection can
    // change the row or table definition between review and execution.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut structures = BTreeMap::new();
    let mut statements = Vec::with_capacity(changes.len());
    for StagedChange { table, change } in changes {
        let structure = match structures.entry(table.clone()) {
            std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
            std::collections::btree_map::Entry::Vacant(slot) => {
                let structure = sqlite::describe(&tx, &table, false)?;
                if !structure.writable {
                    return Err(IssueCode::ReadOnlyTable.into());
                }
                slot.insert(structure)
            }
        };
        let name = table.sqlite_name();
        let mut values = Vec::new();
        let sql = match change {
            Change::Update {
                key,
                column,
                previous,
                value,
            } => {
                editable(structure, &column, &value)?;
                let column = sqlite_ident(&column);
                let predicate = sqlite_predicate(structure, &key, &mut values)?;
                let query = format!("SELECT {column} FROM {name} WHERE {predicate}");
                let mut stmt = tx.prepare(&query)?;
                let mut rows = stmt.query(params_from_iter(&values))?;
                let row = rows.next()?.ok_or(IssueCode::ChangeConflict)?;
                if sqlite_exact(row.get_ref(0)?) != Some(previous) {
                    return Err(IssueCode::ChangeConflict.into());
                }
                values.insert(0, sqlite_value(value));
                format!("UPDATE {name} SET {column} = ? WHERE {predicate}")
            }
            Change::Delete { key } => {
                let predicate = sqlite_predicate(structure, &key, &mut values)?;
                format!("DELETE FROM {name} WHERE {predicate}")
            }
            Change::Insert { values: input } => {
                let mut columns = Vec::new();
                for (column, value) in input {
                    validate_value(field(&structure.fields, &column)?, &value)?;
                    columns.push(sqlite_ident(&column));
                    values.push(sqlite_value(value));
                }
                insert_sql(&name, &columns, &vec!["?"; values.len()].join(", "))
            }
        };
        if tx.execute(&sql, params_from_iter(values))? != 1 {
            return Err(IssueCode::ChangeConflict.into());
        }
        statements.push(sql);
    }
    tx.commit()?;
    Ok(Mutation {
        statements,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

pub(super) fn sqlite_exact(value: ValueRef<'_>) -> Option<Option<String>> {
    match value {
        ValueRef::Null => Some(None),
        ValueRef::Integer(value) => Some(Some(value.to_string())),
        ValueRef::Real(value) => Some(Some(value.to_string())),
        ValueRef::Text(value) if value.len() <= MAX_EDIT_BYTES => {
            Some(Some(std::str::from_utf8(value).ok()?.into()))
        }
        _ => None,
    }
}

fn copy_fields(structure: &Structure) -> Result<Vec<&Field>, Issue> {
    if !structure.writable {
        return Err(IssueCode::ReadOnlyTable.into());
    }
    Ok(structure
        .fields
        .iter()
        .filter(|field| field.editable() && !field.extra.contains("auto_increment"))
        .collect())
}

pub(super) async fn duplicate_postgres(
    client: &Client,
    table: &TableRef,
    key: &[KeyValue],
) -> Result<HashMap<String, Option<String>>, Issue> {
    let structure = postgres::describe(client, table, false).await?;
    let fields = copy_fields(&structure)?;
    let mut values = Vec::new();
    let predicate = pg_predicate(&structure, key, &mut values)?;
    let projection = if fields.is_empty() {
        "1".into()
    } else {
        fields
            .iter()
            .map(|field| {
                format!(
                    "pg_catalog.left({}::text, {})",
                    pg_ident(&field.name),
                    MAX_EDIT_BYTES + 1
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sql = format!(
        "SELECT {projection} FROM {} WHERE {predicate}",
        postgres::table_name(table)
    );
    let row = client
        .query_opt(&sql, &pg_binding(&values))
        .await?
        .ok_or(IssueCode::ChangeConflict)?;
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let value: Option<String> = row.try_get(index)?;
            if value
                .as_ref()
                .is_some_and(|text| text.len() > MAX_EDIT_BYTES)
            {
                return Err(Issue::detail(IssueCode::InvalidChangeValue, &field.name));
            }
            Ok((field.name.clone(), value))
        })
        .collect()
}

pub(super) fn duplicate_sqlite(
    conn: &Connection,
    table: &TableRef,
    key: &[KeyValue],
) -> Result<HashMap<String, Option<String>>, Issue> {
    let structure = sqlite::describe(conn, table, false)?;
    let fields = copy_fields(&structure)?;
    let mut values = Vec::new();
    let predicate = sqlite_predicate(&structure, key, &mut values)?;
    let projection = if fields.is_empty() {
        "1".into()
    } else {
        fields
            .iter()
            .map(|field| sqlite_ident(&field.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let sql = format!(
        "SELECT {projection} FROM {} WHERE {predicate}",
        table.sqlite_name()
    );
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(values))?;
    let row = rows.next()?.ok_or(IssueCode::ChangeConflict)?;
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| {
            let value = sqlite_exact(row.get_ref(index)?)
                .ok_or_else(|| Issue::detail(IssueCode::InvalidChangeValue, &field.name))?;
            Ok((field.name.clone(), value))
        })
        .collect()
}

pub(super) async fn cell_postgres(
    client: &Client,
    table: &TableRef,
    column: &str,
    key: &[KeyValue],
) -> Result<CellDetail, Issue> {
    let structure = postgres::describe(client, table, false).await?;
    let column = pg_ident(&field(&structure.fields, column)?.name);
    let mut values = Vec::new();
    let predicate = pg_predicate(&structure, key, &mut values)?;
    let sql = format!(
        "SELECT pg_catalog.left({column}::text, 1048577) FROM {} WHERE {predicate}",
        postgres::table_name(table)
    );
    let row = client
        .query_opt(&sql, &pg_binding(&values))
        .await?
        .ok_or(IssueCode::ChangeConflict)?;
    Ok(CellDetail::from_text(row.try_get(0)?))
}

pub(super) fn cell_sqlite(
    conn: &Connection,
    table: &TableRef,
    column: &str,
    key: &[KeyValue],
) -> Result<CellDetail, Issue> {
    let structure = sqlite::describe(conn, table, false)?;
    let column = sqlite_ident(&field(&structure.fields, column)?.name);
    let mut values = Vec::new();
    let predicate = sqlite_predicate(&structure, key, &mut values)?;
    let sql = format!(
        "SELECT {column} FROM {} WHERE {predicate}",
        table.sqlite_name()
    );
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(values))?;
    let row = rows.next()?.ok_or(IssueCode::ChangeConflict)?;
    let value = row.get_ref(0)?;
    Ok(match value {
        ValueRef::Text(text) => {
            let end = text.len().min(1024 * 1024);
            let shortened = end < text.len();
            let text = String::from_utf8_lossy(&text[..end]).into_owned();
            let mut cell = CellDetail::from_text(Some(text));
            cell.clipped |= shortened;
            cell
        }
        ValueRef::Blob(bytes) => {
            let shown = bytes.len().min(128 * 1024);
            CellDetail {
                value: Some(crate::database::sqlite::hex(&bytes[..shown])),
                clipped: shown < bytes.len(),
            }
        }
        value => CellDetail::from_text(sqlite_exact(value).flatten()),
    })
}
