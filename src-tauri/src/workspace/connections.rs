use std::time::Duration;

use mysql_async::prelude::Queryable;

use super::Workspace;
use crate::{
    connection_tools,
    database::{self, ColumnInfo, ConnectionInfo, ConnectionInput, ObjectList},
    issue::{Issue, IssueCode},
};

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
