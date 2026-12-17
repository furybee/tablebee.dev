use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::StreamExt;
use mysql_async::{
    prelude::{Protocol, Queryable},
    Column, QueryResult, Row, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::Notify;

use crate::{
    catalog::{self, PageInput},
    database,
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    results::PAGE_ROWS,
    workspace::Workspace,
};

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExportSource {
    Table {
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
    id: String,
    state: &'static str,
    rows: u64,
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
        workspace.options(session)?;
        if self.status().is_some_and(|job| job.state == "running") {
            return Err(IssueCode::Busy.into());
        }
        let (send, receive) = tokio::sync::oneshot::channel();
        app.dialog()
            .file()
            .set_file_name("tablebee.csv")
            .add_filter("CSV", &["csv"])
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

async fn run(workspace: &Workspace, session: u64, source: ExportSource, path: PathBuf, job: &Job) {
    // The destination is only replaced after the export is complete.
    let outcome = async {
        let _operation = workspace.begin_read(session)?;
        let parent = path.parent().ok_or(IssueCode::ExportUnavailable)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        let mut writer = BufWriter::with_capacity(64 * 1024, temporary.as_file_mut());
        let mut active_connection = None;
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
                        let mut conn = workspace.open_active(session).await?;
                        let (query, params) = catalog::export_table_query(&mut conn, &request).await?;
                        active_connection = Some(conn.id());
                        let result = conn.exec_iter(query, params).await?;
                        stream_csv(result, &mut writer, job).await?;
                    }
                    ExportSource::Query { sql, parameters } => {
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
                }
                Ok::<_, Issue>(())
            } => { result?; completed = true; }
        }
        if !completed {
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

fn csv_row<'a>(
    writer: &mut impl Write,
    values: impl Iterator<Item = Option<&'a str>>,
) -> std::io::Result<()> {
    for (index, value) in values.enumerate() {
        if index != 0 {
            writer.write_all(b",")?;
        }
        if let Some(text) = value {
            csv_string(writer, text)?;
        } else {
            writer.write_all(b"\\N")?;
        }
    }
    writer.write_all(b"\r\n")
}

fn csv_string(writer: &mut impl Write, text: &str) -> std::io::Result<()> {
    writer.write_all(b"\"")?;
    let mut pieces = text.split('"');
    if let Some(first) = pieces.next() {
        writer.write_all(first.as_bytes())?;
    }
    for piece in pieces {
        writer.write_all(b"\"\"")?;
        writer.write_all(piece.as_bytes())?;
    }
    writer.write_all(b"\"")
}

fn csv_value(writer: &mut impl Write, value: Value, column: &Column) -> std::io::Result<()> {
    match value {
        Value::NULL => writer.write_all(b"\\N"),
        Value::Bytes(bytes) => {
            if !database::is_binary(column) {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    return csv_string(writer, text);
                }
            }
            writer.write_all(b"\"0x")?;
            for byte in bytes {
                write!(writer, "{byte:02x}")?;
            }
            writer.write_all(b"\"")
        }
        other => csv_string(writer, other.as_sql(true).trim_matches('\'')),
    }
}

async fn stream_csv<P: Protocol + Unpin>(
    mut result: QueryResult<'_, '_, P>,
    writer: &mut impl Write,
    job: &Job,
) -> Result<(), Issue> {
    let Some(mut rows) = result.stream::<Row>().await? else {
        return Err(IssueCode::ExportUnavailable.into());
    };
    let columns = rows.columns();
    if columns.is_empty() {
        return Err(IssueCode::ExportUnavailable.into());
    }
    let names: Vec<_> = columns.iter().map(|column| column.name_str()).collect();
    csv_row(writer, names.iter().map(|name| Some(name.as_ref())))?;
    let mut count = 0;
    while let Some(row) = rows.next().await {
        for (index, (value, column)) in row?.unwrap().into_iter().zip(columns.iter()).enumerate() {
            if index != 0 {
                writer.write_all(b",")?;
            }
            csv_value(writer, value, column)?;
        }
        writer.write_all(b"\r\n")?;
        count += 1;
        if count % 128 == 0 {
            job.status.lock().unwrap().rows = count;
            tokio::task::yield_now().await;
        }
    }
    job.status.lock().unwrap().rows = count;
    Ok(())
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
