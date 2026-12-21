use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tokio::sync::Notify;

use super::{stream::execute, Workspace};
use crate::{
    database::{ColumnInfo, ConnectionInfo},
    issue::{Issue, IssueCode},
    query_tools::Bindings,
    results::{ResultFiles, ResultWriter, DISK_LIMIT, PAGE_ROWS},
};

const MAX_SQL_BYTES: usize = 1024 * 1024;
const MAX_CACHED_QUERIES: usize = 8;

pub(super) struct QueryRun {
    pub(super) status: Mutex<QueryStatus>,
    pub(super) files: ResultFiles,
    pub(super) cancel: Notify,
    started: Instant,
    sorts: Mutex<HashMap<usize, Arc<crate::results::SortedRows>>>,
}

pub struct CachedResult {
    run: Arc<QueryRun>,
    first: u64,
    pub columns: Vec<ColumnInfo>,
    pub count: u64,
    pub clipped: bool,
    order: Option<Arc<crate::results::SortedRows>>,
}

impl CachedResult {
    pub fn page(&self, offset: u64) -> Result<Vec<u8>, Issue> {
        let count = PAGE_ROWS.min(self.count.saturating_sub(offset));
        if let Some(order) = &self.order {
            Ok(self.run.files.sorted_page(order, offset, count)?)
        } else {
            Ok(self.run.files.page(self.first + offset, count)?)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum RunState {
    Running,
    Complete,
    Cancelled,
    Limited,
    Error,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryStatus {
    id: u64,
    revision: u64,
    pub(super) state: RunState,
    elapsed_ms: u64,
    pub(super) sets: Vec<ResultSet>,
    pub(super) message: Option<Issue>,
    pub(super) warning: Option<Issue>,
    pub(super) session_reset: bool,
}

impl QueryStatus {
    pub fn running(&self) -> bool {
        self.state == RunState::Running
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResultSet {
    #[serde(skip)]
    pub(super) first_row: u64,
    pub(super) columns: Vec<ColumnInfo>,
    pub(super) row_count: u64,
    pub(super) affected_rows: Option<String>,
    pub(super) clipped: bool,
}

impl QueryRun {
    pub(super) fn new(id: u64, files: ResultFiles) -> Self {
        Self {
            status: Mutex::new(QueryStatus {
                id,
                revision: 1,
                state: RunState::Running,
                elapsed_ms: 0,
                sets: Vec::new(),
                message: None,
                warning: None,
                session_reset: false,
            }),
            files,
            cancel: Notify::new(),
            started: Instant::now(),
            sorts: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn update(&self, edit: impl FnOnce(&mut QueryStatus)) {
        let mut status = self.status.lock().unwrap();
        edit(&mut status);
        status.revision += 1;
        status.elapsed_ms = self.started.elapsed().as_millis() as u64;
    }

    pub(super) fn running(&self) -> bool {
        self.status.lock().unwrap().state == RunState::Running
    }
}

impl Workspace {
    pub fn cached_result(
        &self,
        session_id: u64,
        query_id: u64,
        set: usize,
    ) -> Result<CachedResult, Issue> {
        let state = self.0.lock().unwrap();
        if !state
            .session
            .as_ref()
            .is_some_and(|session| session.info.session_id == session_id)
        {
            return Err(IssueCode::NotConnected.into());
        }
        let run = state
            .results
            .get(&query_id)
            .cloned()
            .ok_or(IssueCode::ResultUnavailable)?;
        let status = run.status.lock().unwrap();
        if status.state == RunState::Running {
            return Err(IssueCode::Busy.into());
        }
        let result = status
            .sets
            .get(set)
            .filter(|set| !set.columns.is_empty())
            .ok_or(IssueCode::ResultUnavailable)?;
        let order = run.sorts.lock().unwrap().get(&set).cloned();
        Ok(CachedResult {
            run: run.clone(),
            first: result.first_row,
            columns: result.columns.clone(),
            count: result.row_count,
            clipped: result.clipped || status.state != RunState::Complete,
            order,
        })
    }
    pub fn queries(&self) -> Vec<QueryStatus> {
        self.0
            .lock()
            .unwrap()
            .results
            .values()
            .map(|run| run.status.lock().unwrap().clone())
            .collect()
    }

    fn find(&self, id: u64) -> Result<Arc<QueryRun>, Issue> {
        self.0
            .lock()
            .unwrap()
            .results
            .get(&id)
            .cloned()
            .ok_or_else(|| IssueCode::ResultUnavailable.into())
    }
}

pub async fn start_query(
    state: &Workspace,
    sql: String,
    previous: Option<u64>,
    parameters: Option<Bindings>,
) -> Result<u64, Issue> {
    start_query_with_bindings(state, sql, previous, None, parameters)
}

pub fn start_query_with_bindings(
    state: &Workspace,
    sql: String,
    previous: Option<u64>,
    target: Option<&ConnectionInfo>,
    parameters: Option<Bindings>,
) -> Result<u64, Issue> {
    if sql.trim().is_empty() {
        return Err(IssueCode::SqlEmpty.into());
    }
    if sql.len() > MAX_SQL_BYTES {
        return Err(IssueCode::SqlTooLong.into());
    }

    let mut workspace = state.0.lock().unwrap();
    if workspace.is_busy() {
        return Err(IssueCode::Busy.into());
    }
    let session = workspace.session.clone().ok_or(IssueCode::NotConnected)?;
    if target.is_some_and(|target| {
        target.session_id != session.info.session_id
            || target.namespace() != *session.namespace.lock().unwrap()
    }) {
        return Err(IssueCode::McpTargetChanged.into());
    }
    let (files, writer) = reserve_result_files(&mut workspace.results, previous)?;
    workspace.next_id += 1;
    let id = workspace.next_id;
    let run = Arc::new(QueryRun::new(id, files));
    workspace.results.insert(id, Arc::clone(&run));
    workspace.current = Some(Arc::clone(&run));
    let refresh_namespace = target.is_some();
    tauri::async_runtime::spawn_blocking(move || {
        tauri::async_runtime::block_on(execute(
            &run,
            &session,
            sql,
            writer,
            parameters,
            refresh_namespace,
        ));
    });
    Ok(id)
}

fn reserve_result_files(
    results: &mut BTreeMap<u64, Arc<QueryRun>>,
    previous: Option<u64>,
) -> io::Result<(ResultFiles, ResultWriter)> {
    if let Some(previous) = previous {
        results.remove(&previous);
    }
    while results.len() >= MAX_CACHED_QUERIES {
        results.pop_first();
    }
    let mut retained = results
        .values()
        .map(|run| run.files.disk_usage())
        .sum::<u64>();
    while retained > DISK_LIMIT / 4 {
        let Some((_, oldest)) = results.pop_first() else {
            break;
        };
        retained = retained.saturating_sub(oldest.files.disk_usage());
    }
    ResultFiles::with_budget(DISK_LIMIT.saturating_sub(retained))
}

pub fn cancel_query(state: &Workspace, id: u64) -> Result<(), Issue> {
    let run = state.find(id)?;
    if run.running() {
        run.cancel.notify_one();
    }
    Ok(())
}

pub fn query_status(
    state: &Workspace,
    id: u64,
    after_revision: u64,
) -> Result<Option<QueryStatus>, Issue> {
    let run = state.find(id)?;
    let status = run.status.lock().unwrap();
    Ok((status.revision != after_revision).then(|| status.clone()))
}

pub fn release_query(state: &Workspace, id: u64) {
    let mut workspace = state.0.lock().unwrap();
    if workspace.results.get(&id).is_some_and(|run| !run.running()) {
        workspace.results.remove(&id);
        if workspace
            .current
            .as_ref()
            .is_some_and(|run| run.status.lock().unwrap().id == id)
        {
            workspace.current = None;
        }
    }
}

pub async fn sort_query(
    state: &Workspace,
    id: u64,
    set: usize,
    column: Option<usize>,
    descending: bool,
) -> Result<(), Issue> {
    let run = state.find(id)?;
    let (first, count, numeric) = {
        let status = run.status.lock().unwrap();
        if status.state == RunState::Running {
            return Err(IssueCode::Busy.into());
        }
        let result = status.sets.get(set).ok_or(IssueCode::ResultUnavailable)?;
        let numeric = if let Some(index) = column {
            let kind = &result
                .columns
                .get(index)
                .ok_or(IssueCode::ResultUnavailable)?
                .kind;
            matches!(
                kind.as_str(),
                "TINY"
                    | "SHORT"
                    | "LONG"
                    | "LONGLONG"
                    | "INT24"
                    | "DECIMAL"
                    | "NEWDECIMAL"
                    | "FLOAT"
                    | "DOUBLE"
                    | "YEAR"
            )
        } else {
            false
        };
        (result.first_row, result.row_count, numeric)
    };
    tauri::async_runtime::spawn_blocking(move || {
        let sorted = column
            .map(|column| run.files.sort(first, count, column, descending, numeric))
            .transpose()?;
        let mut sorts = run.sorts.lock().unwrap();
        if let Some(sorted) = sorted {
            sorts.insert(set, Arc::new(sorted));
        } else {
            sorts.remove(&set);
        }
        Ok::<_, io::Error>(())
    })
    .await
    .map_err(|error| Issue::detail(IssueCode::AppError, error))??;
    Ok(())
}

pub async fn read_page(
    state: &Workspace,
    id: u64,
    set: usize,
    page: u64,
) -> Result<Vec<u8>, Issue> {
    let run = state.find(id)?;
    let (first, count) = {
        let status = run.status.lock().unwrap();
        let result_set = status.sets.get(set).ok_or(IssueCode::ResultUnavailable)?;
        let offset = page.checked_mul(PAGE_ROWS).ok_or(IssueCode::InvalidPage)?;
        if offset > result_set.row_count {
            return Err(IssueCode::PageUnavailable.into());
        }
        (
            result_set.first_row + offset,
            PAGE_ROWS.min(result_set.row_count - offset),
        )
    };
    let order = run.sorts.lock().unwrap().get(&set).cloned();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(order) = order {
            run.files.sorted_page(&order, page * PAGE_ROWS, count)
        } else {
            run.files.page(first, count)
        }
    })
    .await
    .map_err(|error| Issue::detail(IssueCode::AppError, error))?
    .map_err(Issue::from)
}
