use std::{
    fs::File,
    io::{BufWriter, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use futures_util::StreamExt;
use mysql_async::{prelude::Queryable, Row};

use super::{native, Job, SqlContents, SqlMode};
use crate::{
    catalog::{self, PageInput},
    database::DatabaseEngine,
    issue::{Issue, IssueCode},
    transfer::{identifier, insert_prefix, write_insert, Cell},
    workspace::Workspace,
};

pub(super) async fn table(
    workspace: &Workspace,
    session: u64,
    mut request: PageInput,
    contents: SqlContents,
    mut sink: File,
    job: &Job,
) -> Result<(), Issue> {
    contents.validate()?;
    let engine = workspace.engine(session)?;
    let structure = catalog::table_structure(workspace, session, request.table.clone()).await?;
    if structure.view() && contents.mode == Some(SqlMode::Data) {
        return Err(IssueCode::DefinitionUnavailable.into());
    }
    let include_structure = matches!(contents.mode, Some(SqlMode::Structure | SqlMode::Both));
    let include_data = matches!(contents.mode, Some(SqlMode::Data | SqlMode::Both));
    if contents.drop_existing {
        write_drop(&mut sink, &request.table, engine, structure.object_kind())?;
    }
    if engine == DatabaseEngine::Postgres && include_structure {
        native::dump(
            workspace,
            session,
            None,
            std::slice::from_ref(&request.table),
            SqlMode::Structure,
            sink.try_clone()?,
            job,
        )
        .await?;
    }
    let mut writer = BufWriter::with_capacity(64 * 1024, sink);
    if include_structure && engine != DatabaseEngine::Postgres {
        if structure.definition().is_empty() {
            return Err(IssueCode::DefinitionUnavailable.into());
        }
        writeln!(writer, "{};", structure.definition().trim_end_matches(';'))?;
    }
    if include_data && !structure.view() {
        job.status.lock().unwrap().bytes = None;
        request.columns = structure.insert_columns();
        if request.columns.is_empty() {
            return Err(IssueCode::ExportUnavailable.into());
        }
        let prefix = insert_prefix(
            &request.table,
            &request.columns,
            engine,
            engine == DatabaseEngine::Postgres,
        );
        let mut count = 0;
        if engine == DatabaseEngine::Postgres {
            let conn = workspace.open_postgres(session).await?;
            let selection = catalog::postgres_table_query(&conn.client, &request, false).await?;
            let rows = conn
                .client
                .query_raw(&selection.sql, selection.parameters.iter())
                .await?;
            tokio::pin!(rows);
            while let Some(row) = rows.next().await {
                let row = row?;
                let values = (0..row.len())
                    .map(|index| {
                        row.try_get::<_, Option<&str>>(index)
                            .map(|value| value.map_or(Cell::Null, Cell::Text))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                write_insert(&mut writer, &prefix, engine, values)?;
                count += 1;
                report(job, count).await;
            }
        } else {
            let mut conn = workspace.open_active(session).await?;
            let (query, params) = catalog::export_table_query(&mut conn, &request).await?;
            let mut result = conn.exec_iter(query, params).await?;
            let mut rows = result
                .stream::<Row>()
                .await?
                .ok_or(IssueCode::ExportUnavailable)?;
            let columns = rows.columns();
            while let Some(row) = rows.next().await {
                let row = row?;
                let values = columns
                    .iter()
                    .enumerate()
                    .map(|(i, column)| Cell::mysql(row.as_ref(i).expect("untouched row"), column));
                write_insert(&mut writer, &prefix, engine, values)?;
                count += 1;
                report(job, count).await;
            }
        }
        job.status.lock().unwrap().rows = count;
    }
    writer.flush()?;
    Ok(())
}

async fn report(job: &Job, count: u64) {
    if count % 128 == 0 {
        job.status.lock().unwrap().rows = count;
        tokio::task::yield_now().await;
    }
}

pub(super) fn sqlite_tables(
    conn: &rusqlite::Connection,
    requests: Vec<PageInput>,
    contents: SqlContents,
    writer: &mut impl Write,
    job: &Job,
    cancelled: &AtomicBool,
) -> Result<(), Issue> {
    contents.validate()?;
    let include_structure = matches!(contents.mode, Some(SqlMode::Structure | SqlMode::Both));
    let include_data = matches!(contents.mode, Some(SqlMode::Data | SqlMode::Both));
    writeln!(writer, "PRAGMA foreign_keys=OFF;\nBEGIN;")?;
    let mut count = 0;
    let mut secondary = Vec::new();
    for mut request in requests {
        if request.table.schema != "main" {
            return Err(IssueCode::ExportUnavailable.into());
        }
        let table = request.table.clone();
        let (kind, definition): (String, Option<String>) = conn.query_row(
            "SELECT type, sql FROM main.sqlite_schema WHERE name = ?1 AND type IN ('table', 'view')",
            [&table.name], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if contents.drop_existing {
            let kind = if kind == "view" { "VIEW" } else { "BASE TABLE" };
            write_drop(writer, &table, DatabaseEngine::Sqlite, kind)?;
        }
        if include_structure {
            let definition = definition.ok_or(IssueCode::DefinitionUnavailable)?;
            if kind == "view" {
                secondary.push(definition);
            } else {
                writeln!(writer, "{};", definition.trim_end_matches(';'))?;
                let mut statement = conn.prepare(
                    "SELECT sql FROM main.sqlite_schema WHERE tbl_name = ?1 AND type IN ('index', 'trigger') AND sql IS NOT NULL ORDER BY type, name"
                )?;
                secondary.extend(
                    statement
                        .query_map([&table.name], |row| row.get::<_, String>(0))?
                        .collect::<Result<Vec<_>, _>>()?,
                );
            }
        }
        if kind == "view" || !include_data {
            continue;
        }
        let mut columns = conn.prepare(
            "SELECT name FROM pragma_table_xinfo(?1, 'main') WHERE hidden = 0 ORDER BY cid",
        )?;
        request.columns = columns
            .query_map([&table.name], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        let prefix = insert_prefix(&table, &request.columns, DatabaseEngine::Sqlite, false);
        let selection = catalog::sqlite_table_query(conn, &request, false)?;
        let mut statement = conn.prepare(&selection.sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(&selection.parameters))?;
        while !cancelled.load(Ordering::Relaxed) {
            let Some(row) = rows.next()? else {
                break;
            };
            let values = (0..request.columns.len())
                .map(|index| row.get_ref(index).map(Cell::sqlite))
                .collect::<Result<Vec<_>, _>>()?;
            write_insert(writer, &prefix, DatabaseEngine::Sqlite, values)?;
            count += 1;
            if count % 128 == 0 {
                job.status.lock().unwrap().rows = count;
            }
        }
    }
    for statement in secondary {
        writeln!(writer, "{};", statement.trim_end_matches(';'))?;
    }
    writeln!(writer, "COMMIT;\nPRAGMA foreign_keys=ON;")?;
    job.status.lock().unwrap().rows = count;
    Ok(())
}

fn write_drop(
    out: &mut impl Write,
    table: &catalog::TableRef,
    engine: DatabaseEngine,
    kind: &str,
) -> Result<(), Issue> {
    let kind = match kind {
        "BASE TABLE" => "TABLE",
        "VIEW" => "VIEW",
        "MATERIALIZED VIEW" => "MATERIALIZED VIEW",
        "FOREIGN TABLE" => "FOREIGN TABLE",
        _ => return Err(IssueCode::DefinitionUnavailable.into()),
    };
    let name = identifier(&table.name, engine);
    // Match the qualification of the CREATE statements in the same file.
    if engine == DatabaseEngine::Postgres {
        let schema = identifier(&table.schema, engine);
        writeln!(out, "DROP {kind} IF EXISTS {schema}.{name};")?;
    } else {
        writeln!(out, "DROP {kind} IF EXISTS {name};")?;
    }
    Ok(())
}

pub(super) fn sqlite_backup(
    source: &rusqlite::Connection,
    target: &std::path::Path,
    job: &Job,
    cancelled: &AtomicBool,
) -> Result<(), Issue> {
    use rusqlite::backup::{Backup, StepResult};
    let mut destination = rusqlite::Connection::open(target)?;
    let backup = Backup::new(source, &mut destination)?;
    let mut waits = 0;
    while !cancelled.load(Ordering::Relaxed) {
        let step = backup.step(128)?;
        let progress = backup.progress();
        job.status.lock().unwrap().pages =
            Some((progress.pagecount - progress.remaining).max(0) as u64);
        match step {
            StepResult::Done => return Ok(()),
            StepResult::More => {
                waits = 0;
            }
            _ if waits < 100 => {
                waits += 1;
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            _ => return Err(IssueCode::Busy.into()),
        }
    }
    Err(IssueCode::ExportCancelled.into())
}
