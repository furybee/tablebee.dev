use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mysql_async::prelude::Queryable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Notify;

use crate::{
    catalog::{self, PageInput},
    database::{self, sqlite, DatabaseEngine},
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    results::PAGE_ROWS,
    workspace::Workspace,
};

mod csv;
mod json;
mod native;
mod sql;

pub(crate) use csv::csv_row;
use csv::{stream_csv, stream_postgres_csv, stream_sqlite_csv};

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExportSource {
    Table {
        request: PageInput,
    },
    JsonTable {
        request: PageInput,
    },
    Query {
        sql: String,
        #[serde(default)]
        parameters: Bindings,
    },
    Cached {
        id: u64,
        set: usize,
    },
    SqlTable {
        request: PageInput,
        #[serde(flatten)]
        contents: SqlContents,
    },
    Dump {
        database: Option<String>,
        #[serde(default)]
        tables: Vec<catalog::TableRef>,
        mode: SqlMode,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SqlMode {
    Structure,
    Data,
    Both,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SqlContents {
    pub mode: Option<SqlMode>,
    #[serde(default)]
    pub drop_existing: bool,
}

impl SqlContents {
    fn validate(self) -> Result<(), Issue> {
        if matches!(
            (self.mode, self.drop_existing),
            (None, false) | (Some(SqlMode::Data), true)
        ) {
            return Err(IssueCode::ExportUnavailable.into());
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct CsvExports(Mutex<Option<Arc<Job>>>);

struct Job {
    status: Mutex<ExportStatus>,
    cancel: Notify,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportStatus {
    pub(crate) id: String,
    state: &'static str,
    rows: u64,
    pages: Option<u64>,
    bytes: Option<u64>,
    contains_previews: bool,
    issue: Option<Issue>,
}

impl CsvExports {
    pub fn status(&self) -> Option<ExportStatus> {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .map(|job| job.status.lock().unwrap().clone())
    }

    pub fn cancel(&self, id: &str) -> Result<(), Issue> {
        let lock = self.0.lock().unwrap();
        let job = lock
            .as_ref()
            .filter(|job| job.status.lock().unwrap().id == id)
            .ok_or(IssueCode::ExportUnavailable)?;
        job.cancel.notify_one();
        Ok(())
    }

    pub async fn pick(
        &self,
        app: &AppHandle,
        workspace: Workspace,
        session: u64,
        source: ExportSource,
    ) -> Result<Option<ExportStatus>, Issue> {
        let engine = workspace.engine(session)?;
        if matches!(&source, ExportSource::Query { .. }) {
            workspace.require_mysql(session)?;
        }
        if self.status().is_some_and(|job| job.state == "running") {
            return Err(IssueCode::Busy.into());
        }
        let (send, receive) = tokio::sync::oneshot::channel();
        let (label, extension) = match &source {
            ExportSource::Dump { tables, .. }
                if engine == DatabaseEngine::Sqlite && tables.is_empty() =>
            {
                ("SQLite", "sqlite")
            }
            ExportSource::SqlTable { .. } | ExportSource::Dump { .. } => ("SQL", "sql"),
            ExportSource::JsonTable { .. } => ("JSON", "json"),
            _ => ("CSV", "csv"),
        };
        let basename = match &source {
            ExportSource::Table { request }
            | ExportSource::JsonTable { request }
            | ExportSource::SqlTable { request, .. } => request.table.name.as_str(),
            _ => "tablebee",
        };
        let basename: String = basename
            .chars()
            .take(100)
            .map(|character| {
                if character.is_control() || "<>:\"/\\|?*".contains(character) {
                    '_'
                } else {
                    character
                }
            })
            .collect();
        let basename = basename.trim_matches([' ', '.']);
        let name = format!(
            "{}.{extension}",
            if basename.is_empty() {
                "tablebee"
            } else {
                basename
            }
        );
        app.dialog()
            .file()
            .set_file_name(name)
            .add_filter(label, &[extension])
            .save_file(move |path| {
                let _ = send.send(path);
            });
        let Some(path) = receive.await.map_err(|_| IssueCode::ExportUnavailable)? else {
            return Ok(None);
        };
        self.start(
            workspace,
            session,
            source,
            path.into_path()
                .map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))?,
        )
        .map(Some)
    }

    pub fn start(
        &self,
        workspace: Workspace,
        session: u64,
        source: ExportSource,
        path: PathBuf,
    ) -> Result<ExportStatus, Issue> {
        let mut current = self.0.lock().unwrap();
        if current
            .as_ref()
            .is_some_and(|job| job.status.lock().unwrap().state == "running")
        {
            return Err(IssueCode::Busy.into());
        }
        let initial = ExportStatus {
            id: uuid::Uuid::new_v4().to_string(),
            state: "running",
            rows: 0,
            pages: None,
            bytes: None,
            contains_previews: false,
            issue: None,
        };
        let job = Arc::new(Job {
            status: Mutex::new(initial.clone()),
            cancel: Notify::new(),
        });
        *current = Some(job.clone());
        tauri::async_runtime::spawn_blocking(move || {
            tauri::async_runtime::block_on(run(&workspace, session, source, path, &job));
        });
        Ok(initial)
    }
}

async fn run(
    workspace: &Workspace,
    session: u64,
    source: ExportSource,
    path: PathBuf,
    job: &Arc<Job>,
) {
    // The destination is only replaced after the export is complete.
    let outcome = async {
        let _operation = workspace.begin_read(session)?;
        let parent = path.parent().ok_or(IssueCode::ExportUnavailable)?;
        let sqlite = if workspace.engine(session)? == DatabaseEngine::Sqlite {
            let options = workspace.sqlite_options(session)?;
            if options.protects(&path) {
                return Err(IssueCode::ExportUnavailable.into());
            }
            Some(options)
        } else {
            None
        };
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        let source = match (sqlite, source) {
            (Some(options), ExportSource::SqlTable { request, contents }) => {
                contents.validate()?;
                let connection = Box::new(options.open(true)?);
                let sink = temporary.reopen()?;
                let report = Arc::clone(job);
                sqlite::interruptible(&job.cancel, connection, move |conn, cancelled| {
                    let mut writer = BufWriter::with_capacity(64 * 1024, sink);
                    sql::sqlite_tables(conn, vec![request], contents, &mut writer, &report, cancelled)?;
                    writer.flush()?;
                    Ok::<_, Issue>(())
                }).await?.ok_or(IssueCode::ExportCancelled)??;
                temporary.as_file().sync_all()?;
                temporary.persist(path).map_err(|error| Issue::from(error.error))?;
                return Ok(());
            }
            (Some(options), ExportSource::Dump { database, tables, mode }) => {
                if database.as_deref().is_some_and(|name| name != "main") || tables.len() > 500 {
                    return Err(IssueCode::ExportUnavailable.into());
                }
                let connection = Box::new(options.open(true)?);
                let report = Arc::clone(job);
                let target = temporary.path().to_owned();
                let sink = temporary.reopen()?;
                sqlite::interruptible(&job.cancel, connection, move |conn, cancelled| {
                    if tables.is_empty() {
                        if mode != SqlMode::Both { return Err(IssueCode::ExportUnavailable.into()); }
                        sql::sqlite_backup(conn, &target, &report, cancelled)
                    } else {
                        let mut writer = BufWriter::with_capacity(64 * 1024, sink);
                        sql::sqlite_tables(conn, tables.into_iter().map(PageInput::entire).collect(), SqlContents { mode: Some(mode), drop_existing: false }, &mut writer, &report, cancelled)?;
                        writer.flush()?;
                        Ok(())
                    }
                }).await?.ok_or(IssueCode::ExportCancelled)??;
                temporary.as_file().sync_all()?;
                temporary.persist(path).map_err(|error| Issue::from(error.error))?;
                return Ok(());
            }
            (Some(options), ExportSource::JsonTable { request }) => {
                let connection = Box::new(options.open(true)?);
                let sink = temporary.reopen()?;
                let report = Arc::clone(job);
                sqlite::interruptible(&job.cancel, connection, move |conn, cancelled| {
                    let mut writer = BufWriter::with_capacity(64 * 1024, sink);
                    json::sqlite(conn, &request, &mut writer, &report, cancelled)?;
                    writer.flush()?;
                    Ok::<_, Issue>(())
                }).await?.ok_or(IssueCode::ExportCancelled)??;
                temporary.as_file().sync_all()?;
                temporary.persist(path).map_err(|error| Issue::from(error.error))?;
                return Ok(());
            }
            (Some(options), ExportSource::Table { request }) => {
                let connection = Box::new(options.open(true)?);
                let sink = temporary.reopen()?;
                let report = Arc::clone(job);
                sqlite::interruptible(&job.cancel, connection, move |conn, cancelled| {
                    let mut writer = BufWriter::with_capacity(64 * 1024, sink);
                    stream_sqlite_csv(conn, &request, &mut writer, &report, cancelled)?;
                    writer.flush()?;
                    Ok::<_, Issue>(())
                }).await?.ok_or(IssueCode::ExportCancelled)??;
                temporary.as_file().sync_all()?;
                temporary.persist(path).map_err(|error| Issue::from(error.error))?;
                return Ok(());
            }
            (_, source) => source,
        };
        if matches!(&source, ExportSource::SqlTable { .. } | ExportSource::Dump { .. }) {
            let target = temporary.reopen()?;
            tokio::select! {
                biased;
                _ = job.cancel.notified() => return Err(IssueCode::ExportCancelled.into()),
                result = async {
                    match source {
                        ExportSource::SqlTable { request, contents } => sql::table(workspace, session, request, contents, target, job).await,
                        ExportSource::Dump { database, tables, mode } => native::dump(workspace, session, database.as_deref(), &tables, mode, target, job).await,
                        _ => unreachable!(),
                    }
                } => result?,
            }
            temporary.as_file().sync_all()?;
            temporary.persist(path).map_err(|error| Issue::from(error.error))?;
            return Ok(());
        }
        let mut writer = BufWriter::with_capacity(64 * 1024, temporary.as_file_mut());
        let mut active_connection = None;
        let mut postgres_cancel = None;
        let mut completed = false;
        tokio::select! {
            biased;
            _ = job.cancel.notified() => {}
            result = async {
                match source {
                    ExportSource::Cached { id, set } => {
                        let cached = workspace.cached_result(session, id, set)?;
                        job.status.lock().unwrap().contains_previews = cached.clipped;
                        csv_row(&mut writer, cached.columns.iter().map(|column| Some(column.name.as_str())))?;
                        for offset in (0..cached.count).step_by(PAGE_ROWS as usize) {
                            let data = cached.page(offset)?;
                            let rows: Vec<Vec<Option<String>>> = serde_json::from_slice(&data)
                                .map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))?;
                            for row in &rows { csv_row(&mut writer, row.iter().map(|value| value.as_deref()))?; }
                            job.status.lock().unwrap().rows += rows.len() as u64;
                            tokio::task::yield_now().await;
                        }
                    }
                    ExportSource::Table { request } => {
                        if workspace.engine(session)? == database::DatabaseEngine::Postgres {
                            let conn = workspace.open_postgres(session).await?;
                            let selection = catalog::postgres_table_query(&conn.client, &request, false).await?;
                            postgres_cancel = Some(conn.client.cancel_token());
                            let rows = conn.client.query_raw(&selection.sql, selection.parameters.iter()).await?;
                            stream_postgres_csv(rows, &selection.columns, &mut writer, job).await?;
                        } else {
                            let mut conn = workspace.open_active(session).await?;
                            let (query, params) = catalog::export_table_query(&mut conn, &request).await?;
                            active_connection = Some(conn.id());
                            let result = conn.exec_iter(query, params).await?;
                            stream_csv(result, &mut writer, job).await?;
                        }
                    }
                    ExportSource::JsonTable { request } => {
                        if workspace.engine(session)? == DatabaseEngine::Postgres {
                            let conn = workspace.open_postgres(session).await?;
                            let selection = catalog::postgres_table_query(&conn.client, &request, false).await?;
                            postgres_cancel = Some(conn.client.cancel_token());
                            let rows = conn.client.query_raw(&selection.sql, selection.parameters.iter()).await?;
                            json::postgres(rows, &selection.columns, &mut writer, job).await?;
                        } else {
                            let mut conn = workspace.open_active(session).await?;
                            let (query, params) = catalog::export_table_query(&mut conn, &request).await?;
                            active_connection = Some(conn.id());
                            let result = conn.exec_iter(query, params).await?;
                            json::mysql(result, &mut writer, job).await?;
                        }
                    }
                    ExportSource::Query { sql, parameters } => {
                        workspace.require_mysql(session)?;
                        if sql.len() > 1024 * 1024 { return Err(IssueCode::SqlTooLong.into()); }
                        let mut conn = workspace.open_active(session).await?;
                        let parts = query_tools::inspect(&sql, query_tools::no_backslash(&mut conn).await?);
                        if !parts.readable() { return Err(IssueCode::ExportUnavailable.into()); }
                        let (query, params) = parts.bind(&sql, &parameters)?;
                        conn.query_drop("START TRANSACTION READ ONLY").await?;
                        active_connection = Some(conn.id());
                        let result = conn.exec_iter(query, params).await?;
                        stream_csv(result, &mut writer, job).await?;
                    }
                    ExportSource::SqlTable { .. } | ExportSource::Dump { .. } => unreachable!(),
                }
                Ok::<_, Issue>(())
            } => { result?; completed = true; }
        }
        if !completed {
            if let Some(token) = postgres_cancel {
                let _ = workspace.cancel_postgres(session, token).await;
            }
            if let Some(id) = active_connection {
                if let Ok(options) = workspace.options(session) { let _ = database::kill(options, id).await; }
            }
            return Err(IssueCode::ExportCancelled.into());
        }
        writer.flush()?;
        drop(writer);
        temporary.as_file().sync_all()?;
        temporary.persist(path).map_err(|error| Issue::from(error.error))?;
        Ok::<_, Issue>(())
    }.await;
    let mut status = job.status.lock().unwrap();
    match outcome {
        Ok(()) => status.state = "complete",
        Err(issue) => {
            status.state = if matches!(issue.code, IssueCode::ExportCancelled) {
                "cancelled"
            } else {
                "error"
            };
            status.issue = Some(issue);
        }
    }
}

#[tauri::command]
pub async fn export_csv(
    app: AppHandle,
    exports: State<'_, CsvExports>,
    workspace: State<'_, Workspace>,
    session_id: u64,
    source: ExportSource,
) -> Result<Option<ExportStatus>, Issue> {
    tokio::time::timeout(
        Duration::from_secs(600),
        exports.pick(&app, workspace.inner().clone(), session_id, source),
    )
    .await
    .map_err(|_| IssueCode::ExportCancelled)?
}

#[tauri::command]
pub fn export_status(exports: State<'_, CsvExports>) -> Option<ExportStatus> {
    exports.status()
}

#[tauri::command]
pub fn cancel_export(exports: State<'_, CsvExports>, id: String) -> Result<(), Issue> {
    exports.cancel(&id)
}
