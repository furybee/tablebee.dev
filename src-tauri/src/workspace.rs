use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use mysql_async::{
    prelude::{Protocol, Queryable},
    Conn, Opts, OptsBuilder, QueryResult, Row,
};
use serde::Serialize;
use tokio::sync::{Mutex as AsyncMutex, Notify};

use crate::connection_tools::{self, SshTunnel};
use crate::database::{self, ColumnInfo, ConnectionInfo, ConnectionInput, ObjectList};
use crate::issue::{Issue, IssueCode};
use crate::query_tools::{self, Bindings};
use crate::results::{
    ResultFiles, ResultWriter, DISK_LIMIT, MAX_COLUMNS, MAX_RESULT_SETS, PAGE_ROWS,
};

const PUBLISH_INTERVAL: Duration = Duration::from_millis(125);
const MAX_SQL_BYTES: usize = 1024 * 1024;

#[derive(Clone, Default)]
pub struct Workspace(Arc<Mutex<WorkspaceInner>>);

#[derive(Default)]
struct WorkspaceInner {
    session: Option<Arc<Session>>,
    current: Option<Arc<QueryRun>>,
    connecting: bool,
    mutating: bool,
    results: BTreeMap<u64, Arc<QueryRun>>,
    profiles: HashMap<String, (ConnectionInfo, ConnectionInput)>,
    next_id: u64,
}

struct Session {
    info: ConnectionInfo,
    options: Opts,
    _tunnel: Option<SshTunnel>,
    connection: AsyncMutex<Option<Conn>>,
    database: Mutex<String>,
}

struct QueryRun {
    status: Mutex<QueryStatus>,
    files: ResultFiles,
    cancel: Notify,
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
enum RunState {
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
    state: RunState,
    elapsed_ms: u64,
    sets: Vec<ResultSet>,
    message: Option<Issue>,
    warning: Option<Issue>,
    session_reset: bool,
}

impl QueryStatus {
    pub fn running(&self) -> bool {
        self.state == RunState::Running
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResultSet {
    #[serde(skip)]
    first_row: u64,
    columns: Vec<ColumnInfo>,
    row_count: u64,
    affected_rows: Option<String>,
    clipped: bool,
}

struct Output<'a> {
    run: &'a QueryRun,
    writer: ResultWriter,
    current: Option<(usize, u64)>,
    clipped: bool,
}

enum QueryError {
    Driver(mysql_async::Error),
    Storage(io::Error),
    Limit(IssueCode),
    Connection(Issue),
}

impl From<mysql_async::Error> for QueryError {
    fn from(error: mysql_async::Error) -> Self {
        Self::Driver(error)
    }
}

impl From<io::Error> for QueryError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

impl QueryRun {
    fn update(&self, edit: impl FnOnce(&mut QueryStatus)) {
        let mut status = self.status.lock().unwrap();
        edit(&mut status);
        status.revision += 1;
        status.elapsed_ms = self.started.elapsed().as_millis() as u64;
    }

    fn running(&self) -> bool {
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

    pub fn profiles(&self) -> BTreeMap<String, ConnectionInfo> {
        self.0
            .lock()
            .unwrap()
            .profiles
            .iter()
            .map(|(id, (info, _))| (id.clone(), info.clone()))
            .collect()
    }

    pub fn current_connection(&self) -> Result<ConnectionInfo, Issue> {
        let state = self.0.lock().unwrap();
        let session = state.session.as_ref().ok_or(IssueCode::NotConnected)?;
        let mut info = session.info.clone();
        info.database = session.database.lock().unwrap().clone();
        Ok(info)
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

    fn session(&self, id: u64) -> Result<Arc<Session>, Issue> {
        self.0
            .lock()
            .unwrap()
            .session
            .as_ref()
            .filter(|session| session.info.session_id == id)
            .cloned()
            .ok_or_else(|| IssueCode::NotConnected.into())
    }

    pub fn options(&self, id: u64) -> Result<Opts, Issue> {
        Ok(self.session(id)?.options.clone())
    }

    pub fn begin_mutation(&self, id: u64) -> Result<Operation<'_>, Issue> {
        self.begin_operation(id, true)
    }

    pub fn begin_read(&self, id: u64) -> Result<Operation<'_>, Issue> {
        self.begin_operation(id, false)
    }

    pub async fn open_active(&self, id: u64) -> Result<Conn, Issue> {
        self.session(id)?.open().await
    }

    fn begin_operation(&self, id: u64, writes: bool) -> Result<Operation<'_>, Issue> {
        let mut workspace = self.0.lock().unwrap();
        if workspace.is_busy() {
            return Err(IssueCode::Busy.into());
        }
        let session = workspace
            .session
            .as_ref()
            .filter(|session| session.info.session_id == id)
            .ok_or(IssueCode::NotConnected)?;
        if writes && session.info.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        workspace.mutating = true;
        Ok(Operation(self))
    }
}

pub struct Operation<'a>(&'a Workspace);

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.0 .0.lock().unwrap().mutating = false;
    }
}

impl WorkspaceInner {
    fn install_session(
        &mut self,
        info: ConnectionInfo,
        options: Opts,
        tunnel: Option<SshTunnel>,
        connection: Conn,
    ) {
        self.session = Some(Arc::new(Session {
            database: Mutex::new(info.database.clone()),
            info,
            options,
            _tunnel: tunnel,
            connection: AsyncMutex::new(Some(connection)),
        }));
        self.current = None;
        self.results.clear();
    }

    fn is_busy(&self) -> bool {
        self.connecting || self.mutating || self.current.as_ref().is_some_and(|run| run.running())
    }
}

impl Session {
    async fn open(&self) -> Result<Conn, Issue> {
        let schema = self.database.lock().unwrap().clone();
        let options: Opts = OptsBuilder::from_opts(self.options.clone())
            .db_name((!schema.is_empty()).then_some(schema))
            .into();
        database::open(options).await
    }
}

pub async fn connect(
    state: &Workspace,
    input: ConnectionInput,
    profile_id: String,
) -> Result<ConnectionInfo, Issue> {
    connect_with_credentials(state, input, profile_id, None).await
}

pub async fn connect_with_credentials(
    state: &Workspace,
    mut input: ConnectionInput,
    profile_id: String,
    remember_password: Option<bool>,
) -> Result<ConnectionInfo, Issue> {
    {
        let mut workspace = state.0.lock().unwrap();
        if workspace.is_busy() {
            return Err(IssueCode::Busy.into());
        }
        workspace.connecting = true;
    }

    let connection = async {
        if remember_password.is_some() && input.password.is_empty() {
            input.password = saved_password(&input, &profile_id)
                .await?
                .unwrap_or_default();
        }
        let (options, tunnel) = database::options(&input).await?;
        let connection = database::open(options.clone()).await?;
        if let Some(keep) = remember_password {
            let (id, credentials) = (profile_id.clone(), input.clone());
            tauri::async_runtime::spawn_blocking(move || {
                connection_tools::write_credential(&id, &credentials, keep)
            })
            .await
            .map_err(|error| Issue::detail(IssueCode::CredentialStore, error))??;
        }
        Ok::<_, Issue>((connection, options, tunnel))
    }
    .await;
    let mut workspace = state.0.lock().unwrap();
    workspace.connecting = false;
    let (connection, options, tunnel) = connection?;
    workspace.next_id += 1;
    let info = ConnectionInfo {
        session_id: workspace.next_id,
        name: input.name.trim().into(),
        host: input.host.trim().into(),
        port: input.port,
        user: input.user.trim().into(),
        database: input.database.trim().into(),
        tls: input.tls,
        version: database::version(&connection),
        environment: input.environment,
        read_only: input.read_only,
        ssh: input.ssh.clone(),
    };
    workspace.profiles.insert(profile_id, (info.clone(), input));
    workspace.install_session(info.clone(), options, tunnel, connection);
    Ok(info)
}

pub async fn activate_profile(
    state: &Workspace,
    profile_id: String,
) -> Result<Option<ConnectionInfo>, Issue> {
    let (mut info, input) = {
        let mut workspace = state.0.lock().unwrap();
        if workspace.is_busy() {
            return Err(IssueCode::Busy.into());
        }
        let Some(profile) = workspace.profiles.get(&profile_id).cloned() else {
            return Ok(None);
        };
        workspace.connecting = true;
        profile
    };
    let connection = async {
        let (options, tunnel) = database::options(&input).await?;
        let connection = database::open(options.clone()).await?;
        Ok::<_, Issue>((connection, options, tunnel))
    }
    .await;
    let mut workspace = state.0.lock().unwrap();
    workspace.connecting = false;
    let (connection, options, tunnel) = connection?;
    workspace.next_id += 1;
    info.session_id = workspace.next_id;
    info.version = database::version(&connection);
    workspace.install_session(info.clone(), options, tunnel, connection);
    Ok(Some(info))
}

pub async fn test_connection(input: ConnectionInput) -> Result<String, Issue> {
    let (options, _tunnel) = database::options(&input).await?;
    let connection = database::open(options).await?;
    Ok(database::version(&connection))
}

pub async fn saved_password(
    input: &ConnectionInput,
    profile_id: &str,
) -> Result<Option<String>, Issue> {
    let (input, profile) = (input.clone(), profile_id.to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        connection_tools::read_credential(&profile, &input)
    })
    .await
    .map_err(|error| Issue::detail(IssueCode::CredentialStore, error))?
}

pub async fn query_target(state: &Workspace) -> Result<ConnectionInfo, Issue> {
    let mut info = state.current_connection()?;
    let session = state.session(info.session_id)?;
    let mut connection = session.connection.try_lock().map_err(|_| IssueCode::Busy)?;
    if let Some(conn) = connection.as_mut() {
        let schema: Option<Option<String>> = tokio::time::timeout(
            Duration::from_secs(8),
            conn.query_first("SELECT DATABASE()"),
        )
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
        info.database = schema.flatten().unwrap_or_default();
        *session.database.lock().unwrap() = info.database.clone();
    }
    Ok(info)
}

pub async fn browser_columns(
    state: &Workspace,
    session_id: u64,
    table: crate::catalog::TableRef,
) -> Result<Vec<ColumnInfo>, Issue> {
    database::browser_columns(state.options(session_id)?, table.schema, table.name).await
}

pub async fn disconnect(state: &Workspace) -> Result<(), Issue> {
    let mut workspace = state.0.lock().unwrap();
    if workspace.is_busy() {
        return Err(IssueCode::DisconnectBusy.into());
    }
    workspace.current = None;
    workspace.results.clear();
    workspace.session = None;
    Ok(())
}

pub async fn list_objects(state: &Workspace, schema: Option<String>) -> Result<ObjectList, Issue> {
    let (options, fallback) = {
        let workspace = state.0.lock().unwrap();
        let session = workspace.session.as_ref().ok_or(IssueCode::NotConnected)?;
        let schema = session.database.lock().unwrap().clone();
        (session.options.clone(), schema)
    };
    let schema = schema.or_else(|| (!fallback.is_empty()).then_some(fallback));
    database::list_objects(options, schema).await
}

pub async fn list_columns(
    state: &Workspace,
    schema: String,
    table: String,
) -> Result<Vec<String>, Issue> {
    let options = {
        let workspace = state.0.lock().unwrap();
        workspace
            .session
            .as_ref()
            .ok_or(IssueCode::NotConnected)?
            .options
            .clone()
    };
    database::list_columns(options, schema, table).await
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
            || target.database != *session.database.lock().unwrap()
    }) {
        return Err(IssueCode::McpTargetChanged.into());
    }
    if let Some(previous) = previous {
        workspace.results.remove(&previous);
    }
    while workspace.results.len() >= 8 {
        workspace.results.pop_first();
    }
    let mut retained = workspace
        .results
        .values()
        .map(|run| run.files.disk_usage())
        .sum::<u64>();
    while retained > DISK_LIMIT / 4 {
        let Some((_, oldest)) = workspace.results.pop_first() else {
            break;
        };
        retained = retained.saturating_sub(oldest.files.disk_usage());
    }
    let (files, writer) = ResultFiles::with_budget(DISK_LIMIT.saturating_sub(retained))?;
    workspace.next_id += 1;
    let id = workspace.next_id;
    let run = Arc::new(QueryRun {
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
    });
    workspace.results.insert(id, Arc::clone(&run));
    workspace.current = Some(Arc::clone(&run));
    tauri::async_runtime::spawn_blocking(move || {
        tauri::async_runtime::block_on(execute(&run, &session, sql, writer, parameters));
    });
    Ok(id)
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

pub async fn activate_database(
    state: &Workspace,
    session_id: u64,
    schema: String,
) -> Result<(), Issue> {
    if schema.is_empty() {
        return Err(IssueCode::ObjectUnavailable.into());
    }
    let _operation = state.begin_operation(session_id, false)?;
    let session = state.session(session_id)?;
    let mut connection = session.connection.lock().await;
    if connection.is_none() {
        *connection = Some(session.open().await?);
    }
    let database = schema.replace('`', "``");
    connection
        .as_mut()
        .unwrap()
        .query_drop(format!("USE `{database}`"))
        .await?;
    *session.database.lock().unwrap() = schema;
    Ok(())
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

async fn execute(
    run: &QueryRun,
    session: &Session,
    sql: String,
    writer: ResultWriter,
    parameters: Option<Bindings>,
) {
    let mut output = Output {
        run,
        writer,
        current: None,
        clipped: false,
    };
    let mut session_conn = session.connection.lock().await;
    let mut running_id = None;
    let outcome = tokio::select! {
        biased;
        _ = run.cancel.notified() => None,
        result = async {
            if session_conn.is_none() {
                *session_conn = Some(session.open().await.map_err(QueryError::Connection)?);
            }
            let conn = session_conn.as_mut().expect("session connection is initialized");
            running_id = Some(conn.id());
            read_results(conn, &sql, &mut output, session.info.read_only, parameters.as_ref()).await
        } => Some(result),
    };

    let (mut state, mut message, abort) = match outcome {
        Some(Ok(())) => (RunState::Complete, None, false),
        Some(Err(QueryError::Connection(error))) => (RunState::Error, Some(error), false),
        Some(Err(QueryError::Driver(error))) => (RunState::Error, Some(error.into()), false),
        Some(Err(QueryError::Storage(error))) => (RunState::Error, Some(error.into()), true),
        Some(Err(QueryError::Limit(reason))) => (RunState::Limited, Some(reason.into()), true),
        None => (RunState::Cancelled, Some(IssueCode::Cancelled.into()), true),
    };
    if let Err(error) = output.publish() {
        state = RunState::Error;
        message = Some(error.into());
    }

    let mut session_reset = false;
    let mut warning = None;
    if abort {
        if let Some(id) = running_id {
            if let Err(error) = database::kill(session.options.clone(), id).await {
                warning = Some(Issue::detail(IssueCode::CancelUnconfirmed, error));
            }
            session_conn.take();
            session_reset = true;
        }
    } else if session_conn.as_ref().is_some_and(Conn::is_disconnected) {
        session_conn.take();
        session_reset = true;
    }
    drop(session_conn);
    run.update(|status| {
        status.state = state;
        status.message = message;
        status.warning = warning;
        status.session_reset = session_reset;
    });
}

async fn read_results(
    conn: &mut Conn,
    sql: &str,
    output: &mut Output<'_>,
    read_only: bool,
    parameters: Option<&Bindings>,
) -> Result<(), QueryError> {
    if read_only || parameters.is_some() {
        let parts = query_tools::inspect(
            sql,
            query_tools::no_backslash(conn)
                .await
                .map_err(QueryError::Connection)?,
        );
        if read_only && !parts.readable() {
            return Err(QueryError::Connection(IssueCode::ReadOnlyConnection.into()));
        }
        let empty = Bindings::new();
        let (query, params) = parts
            .bind(sql, parameters.unwrap_or(&empty))
            .map_err(QueryError::Connection)?;
        if read_only {
            conn.query_drop("START TRANSACTION READ ONLY").await?;
        }
        let outcome = async {
            let result = conn.exec_iter(query, params).await?;
            consume_results(result, output).await
        }
        .await;
        if read_only {
            conn.query_drop("ROLLBACK").await?;
        }
        outcome
    } else {
        consume_results(conn.query_iter(sql).await?, output).await
    }
}

async fn consume_results<P: Protocol + Unpin>(
    mut result: QueryResult<'_, '_, P>,
    output: &mut Output<'_>,
) -> Result<(), QueryError> {
    let mut tick = tokio::time::interval(PUBLISH_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    while let Some(mut stream) = result.stream::<Row>().await? {
        let columns = stream.columns();
        if columns.len() > MAX_COLUMNS {
            return Err(QueryError::Limit(IssueCode::ColumnLimit));
        }
        let affected = columns
            .is_empty()
            .then(|| stream.affected_rows().to_string());
        output.start_set(
            columns.iter().map(database::column_info).collect(),
            affected,
        )?;
        loop {
            let item = tokio::select! {
                biased;
                _ = tick.tick() => {
                    output.publish()?;
                    continue;
                }
                item = stream.next() => item,
            };
            let Some(row) = item else { break };
            let (values, clipped) = database::preview_row(row?, &columns);
            output.row(&values, clipped)?;
        }
        output.publish()?;
    }
    Ok(())
}

impl Output<'_> {
    fn start_set(
        &mut self,
        columns: Vec<ColumnInfo>,
        affected_rows: Option<String>,
    ) -> Result<(), QueryError> {
        let index = self.run.status.lock().unwrap().sets.len();
        if index >= MAX_RESULT_SETS {
            return Err(QueryError::Limit(IssueCode::SetLimit));
        }
        let first = self.writer.rows_written();
        self.clipped = false;
        self.current = Some((index, first));
        self.run.update(|status| {
            status.sets.push(ResultSet {
                first_row: first,
                columns,
                row_count: 0,
                affected_rows,
                clipped: false,
            })
        });
        Ok(())
    }

    fn row(&mut self, values: &[Option<String>], clipped: bool) -> Result<(), QueryError> {
        if !self.writer.append(&values)? {
            return Err(QueryError::Limit(IssueCode::CacheLimit));
        }
        self.clipped |= clipped;
        if self
            .current
            .is_some_and(|(_, first)| self.writer.rows_written() == first + 1)
        {
            self.publish()?;
        }
        Ok(())
    }

    fn publish(&mut self) -> io::Result<()> {
        let Some((index, first)) = self.current else {
            return Ok(());
        };
        let row_count = self.writer.rows_written() - first;
        if self.run.status.lock().unwrap().sets[index].row_count == row_count {
            return Ok(());
        }
        self.writer.flush()?;
        self.run.update(|status| {
            let result = &mut status.sets[index];
            result.row_count = row_count;
            result.clipped = self.clipped;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::PAGE_ROWS;

    #[tokio::test]
    #[ignore = "requires a disposable MySQL server; see README"]
    async fn streams_mysql_results_and_cancels_the_session() {
        let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
        let connection = database::open(options.clone()).await.unwrap();
        let session = Session {
            info: ConnectionInfo {
                session_id: 1,
                name: String::new(),
                host: String::new(),
                port: 0,
                user: String::new(),
                database: String::new(),
                tls: false,
                version: String::new(),
                environment: database::Environment::Local,
                read_only: false,
                ssh: None,
            },
            options,
            _tunnel: None,
            connection: AsyncMutex::new(Some(connection)),
            database: Mutex::new(String::new()),
        };
        let names = database::list_columns(
            session.options.clone(),
            "information_schema".into(),
            "SCHEMATA".into(),
        )
        .await
        .unwrap();
        assert!(names.iter().any(|name| name == "SCHEMA_NAME"));

        let (run, writer) = run_pair();
        let sql = "CREATE TEMPORARY TABLE tablebee_stream_test (n BIGINT UNSIGNED);
                   INSERT INTO tablebee_stream_test VALUES (18446744073709551615);
                   SELECT n AS duplicate, NULL AS duplicate FROM tablebee_stream_test;
                   SELECT n FROM tablebee_stream_test WHERE FALSE;";
        execute(&run, &session, sql.into(), writer, None).await;
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Complete, "{:?}", status.message);
            assert_eq!(status.sets.len(), 4);
            assert_eq!(status.sets[1].affected_rows.as_deref(), Some("1"));
            assert_eq!(
                status.sets[2].columns[0].name,
                status.sets[2].columns[1].name
            );
            assert_eq!(status.sets[3].columns.len(), 1);
            assert_eq!(status.sets[3].row_count, 0);
        }
        let row: serde_json::Value =
            serde_json::from_slice(&run.files.page(0, 1).unwrap()).unwrap();
        assert_eq!(row, serde_json::json!([["18446744073709551615", null]]));

        let (run, writer) = run_pair();
        let million_rows = "WITH digits AS (
            SELECT 0 AS n UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
            UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7
            UNION ALL SELECT 8 UNION ALL SELECT 9)
            SELECT a.n, 'tablebee' AS label
            FROM digits a, digits b, digits c, digits d, digits e, digits f";
        let started = Instant::now();
        let (_, readable_while_running) = tokio::join!(
            execute(&run, &session, million_rows.into(), writer, None),
            async {
                loop {
                    let (state, rows) = {
                        let status = run.status.lock().unwrap();
                        (
                            status.state,
                            status.sets.first().map_or(0, |set| set.row_count),
                        )
                    };
                    if state != RunState::Running {
                        break false;
                    }
                    if rows > 0 {
                        let first = run.files.page(0, 1).unwrap();
                        assert!(serde_json::from_slice::<Vec<[String; 2]>>(&first).is_ok());
                        break true;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            },
        );
        assert!(readable_while_running);
        println!("MySQL stream, 1,000,000 rows: {:?}", started.elapsed());
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Complete, "{:?}", status.message);
            assert_eq!(status.sets[0].row_count, 1_000_000);
        }
        let page: Vec<[String; 2]> =
            serde_json::from_slice(&run.files.page(999_900, PAGE_ROWS).unwrap()).unwrap();
        assert_eq!(page.len(), PAGE_ROWS as usize);
        assert!(page.iter().all(|row| row[1] == "tablebee"));

        let (run, writer) = run_pair();
        let before_cancel = Instant::now();
        tokio::join!(
            execute(&run, &session, "SELECT SLEEP(30)".into(), writer, None),
            async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                run.cancel.notify_one();
            },
        );
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Cancelled, "{:?}", status.message);
            assert!(status.session_reset);
            assert!(status.warning.is_none());
        }
        assert!(before_cancel.elapsed() < Duration::from_secs(8));

        let (run, writer) = run_pair();
        execute(&run, &session, "SELECT 42".into(), writer, None).await;
        assert!(run.status.lock().unwrap().state == RunState::Complete);
        assert_eq!(run.files.page(0, 1).unwrap(), br#"[["42"]]"#);
    }

    fn run_pair() -> (QueryRun, ResultWriter) {
        let (files, writer) = ResultFiles::new().unwrap();
        (
            QueryRun {
                status: Mutex::new(QueryStatus {
                    id: 1,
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
            },
            writer,
        )
    }
}
