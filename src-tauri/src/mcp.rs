use std::collections::{HashMap, VecDeque};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State};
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

pub(crate) mod profiles;
mod reviews;
mod tools;
mod transport;

#[cfg(test)]
mod tests;

use profiles::{Config, Principal, Scope};
use reviews::{Operation, Review};
use transport::serve;

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Default)]
pub struct McpServer {
    running: AsyncMutex<Option<Running>>,
    config: Mutex<Option<Arc<Mutex<Config>>>>,
}

struct Running {
    endpoint: Arc<Endpoint>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

#[derive(Clone, Serialize)]
pub struct ServerInfo {
    port: u16,
    url: String,
}

struct Endpoint {
    info: ServerInfo,
    config: Arc<Mutex<Config>>,
    desktop: Workspace,
    app: Option<AppHandle>,
    sessions: Mutex<HashMap<String, Session>>,
    stop: watch::Receiver<bool>,
}

struct Service {
    workspace: Workspace,
    desktop: Workspace,
    scope: Scope,
    app: Option<AppHandle>,
    review: Mutex<Option<Review>>,
    calls: AsyncMutex<()>,
    journal: Mutex<VecDeque<Value>>,
    exports: crate::export::CsvExports,
    revoked: AtomicBool,
}

struct Session {
    protocol: String,
    touched: Instant,
    principal: Principal,
    service: Arc<Service>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.service.revoked.store(true, Ordering::Release);
        self.service.workspace.cancel_active();
        if let Some(export) = self.service.exports.status() {
            let _ = self.service.exports.cancel(&export.id);
        }
    }
}

impl Endpoint {
    fn invalidate(&self, config: &Config) {
        self.sessions
            .lock()
            .unwrap()
            .retain(|_, session| config.contains(&session.principal));
    }

    fn service(&self, scope: Scope) -> Arc<Service> {
        Arc::new(Service {
            workspace: Workspace::default(),
            desktop: self.desktop.clone(),
            scope,
            app: self.app.clone(),
            review: Mutex::new(None),
            calls: AsyncMutex::new(()),
            journal: Mutex::new(VecDeque::new()),
            exports: crate::export::CsvExports::default(),
            revoked: AtomicBool::new(false),
        })
    }
}

fn key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

#[tauri::command]
pub async fn mcp_status(server: State<'_, McpServer>) -> Result<Option<ServerInfo>, Issue> {
    Ok(server
        .running
        .lock()
        .await
        .as_ref()
        .map(|running| running.endpoint.info.clone()))
}

#[tauri::command]
pub async fn mcp_start(
    server: State<'_, McpServer>,
    workspace: State<'_, Workspace>,
    app: AppHandle,
    port: u16,
) -> Result<ServerInfo, Issue> {
    let mut running = server.running.lock().await;
    if let Some(running) = running.as_ref() {
        return Ok(running.endpoint.info.clone());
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
    };
    let config = server.config(&app)?;
    let (stop, receiver) = watch::channel(false);
    let endpoint = Arc::new(Endpoint {
        info: info.clone(),
        config,
        desktop: workspace.inner().clone(),
        app: Some(app),
        sessions: Mutex::new(HashMap::new()),
        stop: receiver,
    });
    let task = tokio::spawn(serve(listener, endpoint.clone()));
    *running = Some(Running {
        endpoint,
        stop,
        task,
    });
    Ok(info)
}

#[tauri::command]
pub async fn mcp_stop(server: State<'_, McpServer>) -> Result<(), Issue> {
    let mut lock = server.running.lock().await;
    if let Some(running) = lock.take() {
        let _ = running.stop.send(true);
        running.endpoint.sessions.lock().unwrap().clear();
        let _ = running.task.await;
    }
    Ok(())
}
