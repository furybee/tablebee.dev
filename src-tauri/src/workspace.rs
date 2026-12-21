use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use mysql_async::{Conn, Opts, OptsBuilder};
use tokio::sync::Mutex as AsyncMutex;

use crate::connection_tools::SshTunnel;
use crate::database::{self, postgres, sqlite, ConnectionInfo, ConnectionInput, DatabaseEngine};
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
    backend: Backend,
    _tunnel: Option<SshTunnel>,
    namespace: Mutex<String>,
}

enum Backend {
    Sqlite {
        options: sqlite::Options,
        connection: Arc<AsyncMutex<rusqlite::Connection>>,
    },
    Mysql {
        options: Opts,
        connection: AsyncMutex<Option<Conn>>,
    },
    Postgres {
        options: Box<postgres::Options>,
        connection: AsyncMutex<Option<postgres::Connection>>,
    },
}

impl Workspace {
    pub(crate) fn cached_profile(&self, id: &str) -> Option<ConnectionInput> {
        self.0
            .lock()
            .unwrap()
            .profiles
            .get(id)
            .map(|(_, input)| input.clone())
    }

    pub(crate) fn cancel_active(&self) {
        if let Some(run) = &self.0.lock().unwrap().current {
            run.cancel.notify_one();
        }
    }

    pub fn current_connection(&self) -> Result<ConnectionInfo, Issue> {
        let state = self.0.lock().unwrap();
        let session = state.session.as_ref().ok_or(IssueCode::NotConnected)?;
        let mut info = session.info.clone();
        info.set_namespace(session.namespace.lock().unwrap().clone());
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
        self.session(id)?.mysql_options().cloned()
    }

    pub(crate) fn dump_endpoint(
        &self,
        id: u64,
    ) -> Result<(ConnectionInfo, u16, Option<String>), Issue> {
        let session = self.session(id)?;
        let port = session
            ._tunnel
            .as_ref()
            .map_or(session.info.port, |tunnel| tunnel.port);
        let password = match &session.backend {
            Backend::Mysql { options, .. } => options.pass().map(str::to_owned),
            Backend::Postgres { options, .. } => options
                .password()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned()),
            Backend::Sqlite { .. } => None,
        };
        Ok((self.current_connection()?, port, password))
    }

    pub fn engine(&self, id: u64) -> Result<DatabaseEngine, Issue> {
        Ok(self.session(id)?.info.engine)
    }

    pub fn require_mysql(&self, id: u64) -> Result<(), Issue> {
        if self.engine(id)? != DatabaseEngine::Mysql {
            return Err(IssueCode::MysqlOnly.into());
        }
        Ok(())
    }

    pub fn begin_mutation(&self, id: u64) -> Result<Operation<'_>, Issue> {
        self.require_mysql(id)?;
        self.begin_write(id)
    }

    pub fn begin_write(&self, id: u64) -> Result<Operation<'_>, Issue> {
        self.begin_operation(id, true)
    }

    pub fn begin_read(&self, id: u64) -> Result<Operation<'_>, Issue> {
        self.begin_operation(id, false)
    }

    pub async fn open_active(&self, id: u64) -> Result<Conn, Issue> {
        let session = self.session(id)?;
        session.open_mysql(session.mysql_options()?).await
    }

    pub fn sqlite_options(&self, id: u64) -> Result<sqlite::Options, Issue> {
        let session = self.session(id)?;
        let Backend::Sqlite { options, .. } = &session.backend else {
            return Err(IssueCode::NotConnected.into());
        };
        Ok(options.clone())
    }

    pub async fn open_postgres(&self, id: u64) -> Result<postgres::Connection, Issue> {
        let session = self.session(id)?;
        let Backend::Postgres { options, .. } = &session.backend else {
            return Err(IssueCode::NotConnected.into());
        };
        session.open_postgres(options).await
    }

    pub async fn cancel_postgres(
        &self,
        id: u64,
        token: tokio_postgres::CancelToken,
    ) -> Result<(), Issue> {
        let session = self.session(id)?;
        let Backend::Postgres { options, .. } = &session.backend else {
            return Err(IssueCode::NotConnected.into());
        };
        options.cancel(token).await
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
        backend: Backend,
        tunnel: Option<SshTunnel>,
    ) {
        self.session = Some(Arc::new(Session {
            namespace: Mutex::new(info.namespace().to_owned()),
            info,
            backend,
            _tunnel: tunnel,
        }));
        self.current = None;
        self.results.clear();
    }

    fn is_busy(&self) -> bool {
        self.connecting || self.mutating || self.current.as_ref().is_some_and(|run| run.running())
    }
}

impl Session {
    fn mysql_options(&self) -> Result<&Opts, Issue> {
        match &self.backend {
            Backend::Mysql { options, .. } => Ok(options),
            Backend::Postgres { .. } | Backend::Sqlite { .. } => Err(IssueCode::MysqlOnly.into()),
        }
    }

    async fn open_mysql(&self, options: &Opts) -> Result<Conn, Issue> {
        let schema = self.namespace.lock().unwrap().clone();
        let options: Opts = OptsBuilder::from_opts(options.clone())
            .db_name((!schema.is_empty()).then_some(schema))
            .into();
        database::open(options).await
    }

    async fn open_postgres(
        &self,
        options: &postgres::Options,
    ) -> Result<postgres::Connection, Issue> {
        let schema = self.namespace.lock().unwrap().clone();
        let conn = options.open().await?;
        if !schema.is_empty() {
            postgres::set_schema(&conn.client, &schema).await?;
        }
        Ok(conn)
    }
}
