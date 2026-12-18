use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::Mutex,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::{
    catalog::{PageInput, TableRef},
    database::DatabaseEngine,
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

static STORE: Mutex<()> = Mutex::new(());
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_VIEWS: usize = 300;

#[derive(Deserialize, Serialize)]
struct Entry {
    scope: Scope,
    name: String,
    view: PageInput,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct Scope {
    engine: DatabaseEngine,
    host: String,
    port: u16,
    user: String,
    database: String,
    table: TableRef,
}

#[derive(Deserialize, JsonSchema)]
pub struct SavedView {
    pub name: String,
    pub view: PageInput,
}

fn scope(workspace: &Workspace, session: u64, table: TableRef) -> Result<Scope, Issue> {
    let info = workspace.current_connection()?;
    if info.session_id != session {
        return Err(IssueCode::NotConnected.into());
    }
    let database = if matches!(
        info.engine,
        DatabaseEngine::Mysql | DatabaseEngine::SingleStore
    ) {
        table.schema.clone()
    } else {
        info.database
    };
    Ok(Scope {
        engine: info.engine,
        host: info.host,
        port: info.port,
        user: info.user,
        database,
        table,
    })
}

fn path(app: &AppHandle) -> Result<PathBuf, Issue> {
    app.path()
        .app_config_dir()
        .map(|directory| directory.join("table-views.json"))
        .map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))
}

fn read(path: &PathBuf) -> Result<Vec<Entry>, Issue> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut buffer = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut buffer)?;
    if buffer.len() > MAX_BYTES {
        return Err(IssueCode::TransferLimit.into());
    }
    serde_json::from_slice(&buffer)
        .map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))
}

fn write(path: &PathBuf, entries: &[Entry]) -> Result<(), Issue> {
    let directory = path.parent().ok_or(IssueCode::ExportUnavailable)?;
    std::fs::create_dir_all(directory)?;
    let bytes = serde_json::to_vec(entries)
        .map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))?;
    if bytes.len() > MAX_BYTES || entries.len() > MAX_VIEWS {
        return Err(IssueCode::TransferLimit.into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path)
        .map_err(|error| Issue::from(error.error))?;
    Ok(())
}

#[derive(Serialize)]
pub struct View {
    name: String,
    view: PageInput,
}

#[tauri::command]
pub fn list_table_views(
    app: AppHandle,
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
) -> Result<Vec<View>, Issue> {
    list(&app, &state, session_id, table)
}

pub fn list(
    app: &AppHandle,
    state: &Workspace,
    session: u64,
    table: TableRef,
) -> Result<Vec<View>, Issue> {
    let scope = scope(state, session, table)?;
    let _lock = STORE.lock().unwrap();
    Ok(read(&path(app)?)?
        .into_iter()
        .filter(|entry| entry.scope == scope)
        .map(|entry| View {
            name: entry.name,
            view: entry.view,
        })
        .collect())
}

#[tauri::command]
pub fn save_table_view(
    app: AppHandle,
    state: State<'_, Workspace>,
    session_id: u64,
    saved: SavedView,
) -> Result<(), Issue> {
    save(&app, &state, session_id, saved)
}

pub fn save(
    app: &AppHandle,
    state: &Workspace,
    session: u64,
    mut saved: SavedView,
) -> Result<(), Issue> {
    let name = saved.name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(IssueCode::InvalidViewName.into());
    }
    let scope = scope(state, session, saved.view.table.clone())?;
    saved.view.page = 0;
    let _lock = STORE.lock().unwrap();
    let path = path(app)?;
    let mut entries = read(&path)?;
    entries.retain(|entry| entry.scope != scope || entry.name != name);
    entries.push(Entry {
        scope,
        name: name.into(),
        view: saved.view,
    });
    write(&path, &entries)
}

#[tauri::command]
pub fn delete_table_view(
    app: AppHandle,
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    name: String,
) -> Result<(), Issue> {
    delete(&app, &state, session_id, table, &name)
}

pub fn delete(
    app: &AppHandle,
    state: &Workspace,
    session: u64,
    table: TableRef,
    name: &str,
) -> Result<(), Issue> {
    let scope = scope(state, session, table)?;
    let _lock = STORE.lock().unwrap();
    let path = path(app)?;
    let mut entries = read(&path)?;
    let before = entries.len();
    entries.retain(|entry| entry.scope != scope || entry.name != name);
    if entries.len() != before {
        write(&path, &entries)?;
    }
    Ok(())
}
