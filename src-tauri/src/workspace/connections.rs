use std::{sync::Arc, time::Duration};

use mysql_async::prelude::Queryable;
use tokio::sync::Mutex as AsyncMutex;

use super::{Backend, Workspace};
use crate::{
    connection_tools,
    database::{
        self, postgres, sqlite, ColumnInfo, ConnectionInfo, ConnectionInput, DatabaseEngine,
        ObjectList,
    },
    issue::{Issue, IssueCode},
};

struct OpenedConnection {
    backend: Backend,
    tunnel: Option<connection_tools::SshTunnel>,
    version: String,
    schema: Option<String>,
}

async fn open_profile(input: &ConnectionInput) -> Result<OpenedConnection, Issue> {
    if input.engine == DatabaseEngine::Sqlite {
        let options = sqlite::Options::new(input)?;
        let (connection, version) = options.connect(input.create_file).await?;
        return Ok(OpenedConnection {
            backend: Backend::Sqlite {
                options,
                connection: Arc::new(AsyncMutex::new(connection)),
            },
            tunnel: None,
            version,
            schema: Some(sqlite::SCHEMA.into()),
        });
    }
    if input.engine == DatabaseEngine::Postgres {
        let tunnel = database::connection_tunnel(input).await?;
        let options = postgres::Options::new(input, tunnel.as_ref()).await?;
        let connection = options.open().await?;
        let version = postgres::version(&connection.client).await?;
        let schema = postgres::current_schema(&connection.client).await?;
        return Ok(OpenedConnection {
            backend: Backend::Postgres {
                options: Box::new(options),
                connection: AsyncMutex::new(Some(connection)),
            },
            tunnel,
            version,
            schema: Some(schema),
        });
    }
    let (options, tunnel) = database::options(input).await?;
    let mut connection = database::open(options.clone()).await?;
    let version = database::version(&mut connection, input.engine).await?;
    Ok(OpenedConnection {
        backend: Backend::Mysql {
            options,
            connection: AsyncMutex::new(Some(connection)),
        },
        tunnel,
        version,
        schema: None,
    })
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

    let remember_password = remember_password.filter(|_| input.engine != DatabaseEngine::Sqlite);
    let connection = async {
        if remember_password.is_some() && input.password.is_empty() {
            input.password = saved_password(&input, &profile_id)
                .await?
                .unwrap_or_default();
        }
        let opened = open_profile(&input).await?;
        if let Some(keep) = remember_password {
            let (id, credentials) = (profile_id.clone(), input.clone());
            tauri::async_runtime::spawn_blocking(move || {
                connection_tools::write_credential(&id, &credentials, keep)
            })
            .await
            .map_err(|error| Issue::detail(IssueCode::CredentialStore, error))??;
        }
        Ok::<_, Issue>(opened)
    }
    .await;
    let mut workspace = state.0.lock().unwrap();
    workspace.connecting = false;
    let OpenedConnection {
        backend,
        tunnel,
        version,
        schema,
    } = connection?;
    workspace.next_id += 1;
    let info = ConnectionInfo {
        engine: input.engine,
        session_id: workspace.next_id,
        name: input.name.trim().into(),
        host: input.host.trim().into(),
        port: input.port,
        user: input.user.trim().into(),
        database: match input.engine {
            DatabaseEngine::Postgres => postgres::database_name(&input.database).into(),
            DatabaseEngine::Sqlite => input.database.clone(),
            _ => input.database.trim().into(),
        },
        schema,
        tls: input.tls,
        tls_ca: input.tls_ca.clone(),
        version,
        environment: input.environment,
        read_only: input.read_only,
        ssh: input.ssh.clone(),
    };
    input.create_file = false;
    workspace.profiles.insert(profile_id, (info.clone(), input));
    workspace.install_session(info.clone(), backend, tunnel);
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
    let connection = open_profile(&input).await;
    let mut workspace = state.0.lock().unwrap();
    workspace.connecting = false;
    let OpenedConnection {
        backend,
        tunnel,
        version,
        schema,
    } = connection?;
    workspace.next_id += 1;
    info.session_id = workspace.next_id;
    info.version = version;
    info.schema = schema;
    workspace.install_session(info.clone(), backend, tunnel);
    Ok(Some(info))
}

pub async fn test_connection(mut input: ConnectionInput) -> Result<String, Issue> {
    input.create_file = false;
    Ok(open_profile(&input).await?.version)
}

pub async fn saved_password(
    input: &ConnectionInput,
    profile_id: &str,
) -> Result<Option<String>, Issue> {
    if input.engine == DatabaseEngine::Sqlite {
        return Ok(None);
    }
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
    let namespace = match &session.backend {
        Backend::Sqlite { .. } => return Ok(info),
        Backend::Mysql { connection, .. } => {
            let mut connection = connection.try_lock().map_err(|_| IssueCode::Busy)?;
            match connection.as_mut() {
                Some(conn) => mysql_namespace(conn).await?,
                None => return Ok(info),
            }
        }
        Backend::Postgres { connection, .. } => {
            let connection = connection.try_lock().map_err(|_| IssueCode::Busy)?;
            match connection.as_ref() {
                Some(conn) => postgres::current_schema(&conn.client).await?,
                None => return Ok(info),
            }
        }
    };
    info.set_namespace(namespace.clone());
    *session.namespace.lock().unwrap() = namespace;
    Ok(info)
}

pub(super) async fn mysql_namespace(conn: &mut mysql_async::Conn) -> Result<String, Issue> {
    let namespace: Option<Option<String>> = tokio::time::timeout(
        Duration::from_secs(8),
        conn.query_first("SELECT DATABASE()"),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    Ok(namespace.flatten().unwrap_or_default())
}

pub async fn browser_columns(
    state: &Workspace,
    session_id: u64,
    table: crate::catalog::TableRef,
) -> Result<Vec<ColumnInfo>, Issue> {
    if state.engine(session_id)? == DatabaseEngine::Sqlite {
        return state
            .sqlite_options(session_id)?
            .read(move |conn| crate::catalog::sqlite::columns(conn, &table))
            .await;
    }
    if state.engine(session_id)? == DatabaseEngine::Postgres {
        let connection = state.open_postgres(session_id).await?;
        return postgres::browser_columns(&connection.client, &table.schema, &table.name).await;
    }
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
    let info = state.current_connection()?;
    let schema =
        schema.or_else(|| (!info.namespace().is_empty()).then(|| info.namespace().to_owned()));
    if info.engine == DatabaseEngine::Sqlite {
        return state
            .sqlite_options(info.session_id)?
            .read(move |conn| sqlite::list_objects(conn, schema.as_deref()))
            .await;
    }
    if info.engine == DatabaseEngine::Postgres {
        let connection = state.open_postgres(info.session_id).await?;
        return postgres::list_objects(&connection.client, schema.as_deref()).await;
    }
    database::list_objects(state.options(info.session_id)?, schema).await
}

pub async fn list_columns(
    state: &Workspace,
    schema: String,
    table: String,
) -> Result<Vec<String>, Issue> {
    let info = state.current_connection()?;
    if matches!(
        info.engine,
        DatabaseEngine::Postgres | DatabaseEngine::Sqlite
    ) {
        let table = crate::catalog::TableRef {
            schema,
            name: table,
        };
        return Ok(browser_columns(state, info.session_id, table)
            .await?
            .into_iter()
            .map(|column| column.name)
            .collect());
    }
    database::list_columns(state.options(info.session_id)?, schema, table).await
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
    match &session.backend {
        Backend::Sqlite { .. } => sqlite::require_schema(&schema)?,
        Backend::Mysql {
            connection,
            options,
        } => {
            let mut connection = connection.lock().await;
            if connection.is_none() {
                *connection = Some(session.open_mysql(options).await?);
            }
            let database = schema.replace('`', "``");
            connection
                .as_mut()
                .unwrap()
                .query_drop(format!("USE `{database}`"))
                .await?;
        }
        Backend::Postgres {
            connection,
            options,
        } => {
            let mut connection = connection.lock().await;
            if connection
                .as_ref()
                .is_none_or(|conn| conn.client.is_closed())
            {
                *connection = Some(session.open_postgres(options).await?);
            }
            postgres::set_schema(&connection.as_ref().unwrap().client, &schema).await?;
        }
    }
    *session.namespace.lock().unwrap() = schema;
    Ok(())
}
