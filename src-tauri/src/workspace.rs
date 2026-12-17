use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use mysql_async::{Conn, Opts, OptsBuilder};
use tokio::sync::Mutex as AsyncMutex;

use crate::connection_tools::SshTunnel;
use crate::database::{self, ConnectionInfo, ConnectionInput};
use crate::issue::{Issue, IssueCode};

mod connections;
mod queries;
mod stream;

pub use connections::{
    activate_database, activate_profile, browser_columns, connect, connect_with_credentials,
    disconnect, list_columns, list_objects, query_target, saved_password, test_connection,
};
pub use queries::{
    cancel_query, query_status, read_page, release_query, sort_query, start_query,
    start_query_with_bindings, QueryStatus,
};

use queries::QueryRun;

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

impl Workspace {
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
