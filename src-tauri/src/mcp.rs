use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tokio::{
    net::TcpListener,
    sync::{watch, Mutex as AsyncMutex},
    task::JoinHandle,
};
use uuid::Uuid;

use crate::{
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

mod reviews;
mod tools;
mod transport;

#[cfg(test)]
mod tests;

use reviews::{Operation, Review};
use transport::serve;

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Default)]
pub struct McpServer(AsyncMutex<Option<Running>>);

struct Running {
    info: ServerInfo,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

#[derive(Clone, Serialize)]
pub struct ServerInfo {
    port: u16,
    url: String,
    token: String,
}

struct Service {
    workspace: Workspace,
    app: Option<AppHandle>,
    info: ServerInfo,
    sessions: Mutex<HashMap<String, Session>>,
    journal: Mutex<VecDeque<Value>>,
    stop: watch::Receiver<bool>,
}

struct Session {
    protocol: String,
    touched: Instant,
    review: Option<Review>,
}

fn key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn token(app: &AppHandle) -> Result<String, Issue> {
    let path = app
        .path()
        .app_config_dir()
        .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
    std::fs::create_dir_all(&path)?;
    let path = path.join("mcp-token");
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let value = match options.write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            let value = key();
            file.write_all(value.as_bytes())?;
            value
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            std::fs::read_to_string(path)?
        }
        Err(error) => return Err(error.into()),
    };
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Issue::detail(
            IssueCode::AppError,
            "Invalid TableBee MCP token file",
        ));
    }
    Ok(value)
}

#[tauri::command]
pub async fn mcp_status(server: State<'_, McpServer>) -> Result<Option<ServerInfo>, Issue> {
    Ok(server
        .0
        .lock()
        .await
        .as_ref()
        .map(|running| running.info.clone()))
}

#[tauri::command]
pub async fn mcp_start(
    server: State<'_, McpServer>,
    workspace: State<'_, Workspace>,
    app: AppHandle,
    port: u16,
) -> Result<ServerInfo, Issue> {
    let mut running = server.0.lock().await;
    if let Some(running) = running.as_ref() {
        return Ok(running.info.clone());
    }
    if port == 0 {
        return Err(IssueCode::McpPort.into());
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| Issue::detail(IssueCode::McpBind, error))?;
    let info = ServerInfo {
        port,
        url: format!("http://127.0.0.1:{port}/mcp"),
        token: token(&app)?,
    };
    let (stop, receiver) = watch::channel(false);
    let service = Arc::new(Service {
        info: info.clone(),
        workspace: workspace.inner().clone(),
        app: Some(app),
        sessions: Mutex::new(HashMap::new()),
        journal: Mutex::new(VecDeque::new()),
        stop: receiver,
    });
    let task = tokio::spawn(serve(listener, service));
    *running = Some(Running {
        info: info.clone(),
        stop,
        task,
    });
    Ok(info)
}

#[tauri::command]
pub async fn mcp_stop(server: State<'_, McpServer>) -> Result<(), Issue> {
    let mut lock = server.0.lock().await;
    if let Some(running) = lock.take() {
        let _ = running.stop.send(true);
        let _ = running.task.await;
    }
    Ok(())
}
