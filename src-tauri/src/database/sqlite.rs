use std::{
    fmt::Write,
    fs::OpenOptions,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use rusqlite::{
    hooks::{AuthAction, AuthContext, Authorization},
    types::ValueRef,
    Connection, OpenFlags, Row, Statement,
};
use tokio::sync::Notify;

use super::{ColumnInfo, ConnectionInput, DatabaseObject, ObjectList};
use crate::{
    issue::{Issue, IssueCode},
    query_tools::Bindings,
    results::{MAX_CELL_BYTES, MAX_ROW_TEXT_BYTES},
};

pub const SCHEMA: &str = "main";
const BUSY_TIMEOUT: Duration = Duration::from_secs(2);
const READ_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone)]
pub struct Options {
    path: PathBuf,
    read_only: bool,
    isolated: bool,
}

impl Options {
    pub fn new(input: &ConnectionInput) -> Result<Self, Issue> {
        let path = PathBuf::from(&input.database);
        if !path.is_absolute() || input.name.trim().is_empty() || input.ssh.is_some() {
            return Err(IssueCode::SqliteFile.into());
        }
        if input.create_file && input.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        Ok(Self {
            path,
            read_only: input.read_only,
            isolated: input.mcp_scoped,
        })
    }

    pub async fn connect(&self, create: bool) -> Result<(Connection, String), Issue> {
        let options = self.clone();
        blocking(move || {
            if create {
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&options.path)
                    .map_err(|error| {
                        if error.kind() == std::io::ErrorKind::AlreadyExists {
                            IssueCode::SqliteFileExists.into()
                        } else {
                            Issue::detail(IssueCode::SqliteFile, error)
                        }
                    })?;
            }
            let conn = options.open(options.read_only)?;
            if create {
                conn.pragma_update(None, "user_version", 0)?;
            }
            // Read the header so the connection test also rejects non-SQLite files.
            conn.pragma_query_value(None, "schema_version", |row| row.get::<_, i64>(0))?;
            Ok((conn, rusqlite::version().into()))
        })
        .await
    }

    pub fn open(&self, read_only: bool) -> Result<Connection, Issue> {
        let access = if read_only || self.read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        };
        let mut conn =
            Connection::open_with_flags(&self.path, access | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        conn.pragma_update(None, "trusted_schema", false)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        if read_only || self.read_only {
            conn.pragma_update(None, "query_only", true)?;
        }
        if read_only || self.read_only || self.isolated {
            conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
                AuthAction::Attach { .. } => Authorization::Deny,
                AuthAction::Pragma {
                    pragma_name,
                    pragma_value: Some(_),
                } if pragma_name.eq_ignore_ascii_case("query_only") => Authorization::Deny,
                _ => Authorization::Allow,
            }))?;
        }
        Ok(conn)
    }

    pub async fn read<T: Send + 'static>(
        self,
        operation: impl FnOnce(&Connection) -> Result<T, Issue> + Send + 'static,
    ) -> Result<T, Issue> {
        blocking(move || {
            let mut conn = self.open(true)?;
            let deadline = Instant::now() + READ_TIMEOUT;
            conn.progress_handler(2000, Some(move || Instant::now() >= deadline))?;
            let result = operation(&conn);
            if result.is_err() && Instant::now() >= deadline {
                return Err(IssueCode::ExplorerTimeout.into());
            }
            result
        })
        .await
    }

    pub async fn write<T: Send + 'static>(
        self,
        operation: impl FnOnce(&mut Connection) -> Result<T, Issue> + Send + 'static,
    ) -> Result<T, Issue> {
        if self.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        blocking(move || operation(&mut self.open(false)?)).await
    }

    pub fn protects(&self, destination: &Path) -> bool {
        let Ok(destination) = destination.canonicalize() else {
            return false;
        };
        let Ok(path) = self.path.canonicalize() else {
            return false;
        };
        destination == path
            || ["-wal", "-shm", "-journal"].iter().any(|suffix| {
                let mut sidecar = path.as_os_str().to_os_string();
                sidecar.push(suffix);
                destination == Path::new(&sidecar)
            })
    }
}

async fn blocking<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, Issue> + Send + 'static,
) -> Result<T, Issue> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|error| Issue::detail(IssueCode::AppError, error))?
}

// Wait for SQLite to acknowledge interruption before returning the connection
// to the workspace or publishing a cancelled export.
pub async fn interruptible<T: Send + 'static, C>(
    cancel: &Notify,
    mut connection: C,
    operation: impl FnOnce(&Connection, &AtomicBool) -> T + Send + 'static,
) -> Result<Option<T>, Issue>
where
    C: std::ops::DerefMut<Target = Connection> + Send + 'static,
{
    let interrupt = connection.get_interrupt_handle();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let worker = tauri::async_runtime::spawn_blocking(move || {
        let progress = Arc::clone(&flag);
        connection.progress_handler(1000, Some(move || progress.load(Ordering::Relaxed)))?;
        let result = operation(&connection, &flag);
        connection.progress_handler(0, None::<fn() -> bool>)?;
        Ok::<_, Issue>(result)
    });
    let mut worker = std::pin::pin!(worker);
    tokio::select! {
        biased;
        result = &mut worker => result.map_err(|error| Issue::detail(IssueCode::AppError, error))?.map(Some),
        _ = cancel.notified() => {
            cancelled.store(true, Ordering::Relaxed);
            interrupt.interrupt();
            worker.await.map_err(|error| Issue::detail(IssueCode::AppError, error))??;
            Ok(None)
        }
    }
}

pub fn require_schema(schema: &str) -> Result<(), Issue> {
    if schema != SCHEMA {
        return Err(IssueCode::ObjectUnavailable.into());
    }
    Ok(())
}

pub fn list_objects(conn: &Connection, schema: Option<&str>) -> Result<ObjectList, Issue> {
    require_schema(schema.unwrap_or(SCHEMA))?;
    let mut statement = conn.prepare(
        "SELECT name, type FROM main.sqlite_schema WHERE type IN ('table', 'view')
         AND substr(name, 1, 7) <> 'sqlite_' ORDER BY name LIMIT 2001",
    )?;
    let mut objects = statement
        .query_map([], |row| {
            let kind: String = row.get(1)?;
            Ok(DatabaseObject {
                schema: SCHEMA.into(),
                name: row.get(0)?,
                kind: if kind == "view" { "VIEW" } else { "BASE TABLE" }.into(),
                engine: None,
                collation: None,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let limited = objects.len() > 2000;
    objects.truncate(2000);
    Ok(ObjectList {
        schemas: vec![SCHEMA.into()],
        objects,
        routines: Vec::new(),
        limited,
    })
}

pub fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub fn columns(statement: &Statement<'_>) -> Vec<ColumnInfo> {
    statement
        .columns()
        .into_iter()
        .map(|column| ColumnInfo {
            name: column.name().into(),
            kind: column.decl_type().unwrap_or("").into(),
        })
        .collect()
}

pub fn bind(statement: &mut Statement<'_>, parameters: &Bindings) -> Result<(), Issue> {
    for index in 1..=statement.parameter_count() {
        let name = statement.parameter_name(index).unwrap_or("?");
        let value = name
            .strip_prefix([':', '$', '@'])
            .and_then(|name| parameters.get(name))
            .ok_or_else(|| Issue::detail(IssueCode::QueryParameter, name))?;
        statement.raw_bind_parameter(index, value)?;
    }
    Ok(())
}

pub fn preview_row(row: &Row<'_>, count: usize) -> rusqlite::Result<(Vec<Option<String>>, bool)> {
    let mut remaining = MAX_ROW_TEXT_BYTES;
    let mut clipped = false;
    let values = (0..count)
        .map(|index| {
            let value = row.get_ref(index)?;
            let mut shortened = false;
            let text = match value {
                ValueRef::Null => return Ok(None),
                ValueRef::Blob(bytes) => {
                    let shown = bytes.len().min(24).min(remaining.saturating_sub(2) / 2);
                    shortened = shown < bytes.len();
                    hex(&bytes[..shown])
                }
                ValueRef::Text(bytes) => {
                    let mut end = bytes.len().min(MAX_CELL_BYTES).min(remaining);
                    if end < bytes.len() {
                        while end > 0 && bytes[end] & 0b1100_0000 == 0b1000_0000 {
                            end -= 1;
                        }
                        shortened = true;
                    }
                    String::from_utf8_lossy(&bytes[..end]).into_owned()
                }
                ValueRef::Integer(number) => number.to_string(),
                ValueRef::Real(number) => number.to_string(),
            };
            let text = if text.len() > remaining {
                shortened = true;
                String::new()
            } else {
                text
            };
            remaining = remaining.saturating_sub(text.len());
            clipped |= shortened;
            Ok(Some(if shortened {
                format!("{text}…")
            } else {
                text
            }))
        })
        .collect::<rusqlite::Result<_>>()?;
    Ok((values, clipped))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2 + 2);
    text.push_str("0x");
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}
