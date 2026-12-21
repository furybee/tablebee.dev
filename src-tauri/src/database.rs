use mysql_async::{prelude::Queryable, Conn, Opts, OptsBuilder, SslOpts};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::Duration};

use crate::connection_tools::{self, SshConfig, SshTunnel};
use crate::issue::{Issue, IssueCode};
pub mod postgres;
mod row_preview;
pub mod sqlite;

pub(crate) use row_preview::is_binary;
pub use row_preview::{column_info, preview_row};

const PACKET_LIMIT: usize = 16 * 1024 * 1024;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(8);
const EXPLORER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DatabaseEngine {
    #[default]
    Mysql,
    SingleStore,
    Postgres,
    Sqlite,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Environment {
    #[default]
    Local,
    Testing,
    Development,
    Staging,
    Production,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInput {
    #[serde(default)]
    pub engine: DatabaseEngine,
    pub name: String,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub user: String,
    #[serde(default, skip_serializing)]
    pub password: String,
    pub database: String,
    #[serde(default, skip_serializing)]
    pub create_file: bool,
    #[serde(skip)]
    pub(crate) mcp_scoped: bool,
    #[serde(default)]
    pub tls: bool,
    pub tls_ca: Option<String>,
    #[serde(default)]
    pub environment: Environment,
    #[serde(default)]
    pub read_only: bool,
    pub ssh: Option<SshConfig>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub engine: DatabaseEngine,
    pub session_id: u64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    pub tls: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_ca: Option<String>,
    pub version: String,
    pub environment: Environment,
    pub read_only: bool,
    pub ssh: Option<SshConfig>,
}

impl ConnectionInfo {
    pub fn namespace(&self) -> &str {
        self.schema.as_deref().unwrap_or(&self.database)
    }

    pub fn set_namespace(&mut self, namespace: String) {
        if matches!(
            self.engine,
            DatabaseEngine::Postgres | DatabaseEngine::Sqlite
        ) {
            self.schema = Some(namespace);
        } else {
            self.database = namespace;
        }
    }
}

#[derive(Serialize)]
pub struct DatabaseObject {
    pub schema: String,
    pub name: String,
    pub kind: String,
    pub engine: Option<String>,
    pub collation: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectList {
    pub schemas: Vec<String>,
    pub objects: Vec<DatabaseObject>,
    pub routines: Vec<crate::catalog::Routine>,
    pub limited: bool,
}

#[derive(Clone, Serialize)]
pub struct ColumnInfo {
    pub name: String,
    pub kind: String,
}

pub async fn connection_tunnel(input: &ConnectionInput) -> Result<Option<SshTunnel>, Issue> {
    let host = input.host.trim();
    let user = input.user.trim();
    if input.name.trim().is_empty()
        || host.is_empty()
        || host
            .chars()
            .any(|character| character.is_whitespace() || character == '/')
        || user.is_empty()
        || input.port == 0
    {
        return Err(IssueCode::InvalidConnection.into());
    }
    if input.engine != DatabaseEngine::Mysql && input.read_only && !input.mcp_scoped {
        return Err(IssueCode::MysqlOnly.into());
    }
    match &input.ssh {
        Some(config) => connection_tools::open_tunnel(config, host, input.port)
            .await
            .map(Some),
        None => Ok(None),
    }
}

pub async fn options(input: &ConnectionInput) -> Result<(Opts, Option<SshTunnel>), Issue> {
    let tunnel = connection_tunnel(input).await?;
    let host = input.host.trim();
    let ssl = input.tls.then(|| {
        let mut ssl = SslOpts::default();
        if let Some(path) = input
            .tls_ca
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
        {
            ssl = ssl
                .with_root_certs(vec![PathBuf::from(path).into()])
                .with_disable_built_in_roots(true);
        }
        if tunnel.is_some() {
            ssl.with_danger_tls_hostname_override(Some(
                host.trim_matches(&['[', ']'][..]).to_owned(),
            ))
        } else {
            ssl
        }
    });
    let options = OptsBuilder::default()
        .ip_or_hostname(if tunnel.is_some() { "127.0.0.1" } else { host })
        .tcp_port(tunnel.as_ref().map_or(input.port, |tunnel| tunnel.port))
        .user(Some(input.user.trim()))
        .pass(Some(input.password.clone()))
        .db_name((!input.database.trim().is_empty()).then(|| input.database.trim().to_owned()))
        .prefer_socket(false)
        .stmt_cache_size(8)
        .max_allowed_packet(Some(PACKET_LIMIT))
        .ssl_opts(ssl)
        .into();
    Ok((options, tunnel))
}

pub async fn version(connection: &mut Conn, engine: DatabaseEngine) -> Result<String, Issue> {
    if engine == DatabaseEngine::SingleStore {
        let version: Option<String> = tokio::time::timeout(
            CONNECTION_TIMEOUT,
            connection.query_first("SELECT @@memsql_version"),
        )
        .await
        .map_err(|_| IssueCode::ConnectionTimeout)?
        .map_err(|error| match &error {
            mysql_async::Error::Server(server) if server.code == 1193 => {
                IssueCode::ExpectedSingleStore.into()
            }
            _ => Issue::from(error),
        })?;
        return version
            .filter(|version| !version.is_empty())
            .ok_or_else(|| IssueCode::ExpectedSingleStore.into());
    }
    let (major, minor, patch) = connection.server_version();
    Ok(format!("{major}.{minor}.{patch}"))
}

pub async fn list_columns(opts: Opts, schema: String, table: String) -> Result<Vec<String>, Issue> {
    let mut conn = open(opts).await?;
    tokio::time::timeout(
        EXPLORER_TIMEOUT,
        conn.exec(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
            (schema, table),
        ),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
    .map_err(Issue::from)
}

pub async fn browser_columns(
    opts: Opts,
    schema: String,
    table: String,
) -> Result<Vec<ColumnInfo>, Issue> {
    let mut conn = open(opts).await?;
    let rows: Vec<(String, String)> = tokio::time::timeout(
        EXPLORER_TIMEOUT,
        conn.exec(
            "SELECT COLUMN_NAME, COLUMN_TYPE FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
            (schema, table),
        ),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    Ok(rows
        .into_iter()
        .map(|(name, kind)| ColumnInfo { name, kind })
        .collect())
}

pub async fn open(opts: Opts) -> Result<Conn, Issue> {
    tokio::time::timeout(CONNECTION_TIMEOUT, Conn::new(opts))
        .await
        .map_err(|_| IssueCode::ConnectionTimeout)?
        .map_err(Issue::from)
}

pub async fn list_objects(opts: Opts, schema: Option<String>) -> Result<ObjectList, Issue> {
    let mut conn = open(opts).await?;
    let result = tokio::time::timeout(EXPLORER_TIMEOUT, async {
        let mut schemas: Vec<String> = conn
            .query("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME LIMIT 501")
            .await?;
        let schema_limit = schemas.len() > 500;
        schemas.truncate(500);

        let mut objects: Vec<(String, String, String, Option<String>, Option<String>)> = conn
            .exec(
                "SELECT TABLE_SCHEMA, TABLE_NAME, TABLE_TYPE, ENGINE, TABLE_COLLATION FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) ORDER BY TABLE_NAME LIMIT 2001",
                (schema.as_deref(),),
            )
            .await?;
        let mut routines: Vec<(String, String, String)> = conn.exec(
            "SELECT ROUTINE_SCHEMA, ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES \
             WHERE ROUTINE_SCHEMA = COALESCE(?, DATABASE()) ORDER BY ROUTINE_NAME LIMIT 2001",
            (schema.as_deref(),),
        ).await?;
        let limited = schema_limit || objects.len() > 2000 || routines.len() > 2000;
        objects.truncate(2000);
        routines.truncate(2000);
        Ok::<_, mysql_async::Error>(ObjectList {
            schemas,
            objects: objects.into_iter().map(|(schema, name, kind, engine, collation)| DatabaseObject { schema, name, kind, engine, collation }).collect(),
            routines: routines.into_iter().map(|(schema, name, kind)| crate::catalog::Routine {
                schema, name, kind: if kind == "FUNCTION" { crate::catalog::RoutineKind::Function } else { crate::catalog::RoutineKind::Procedure },
                oid: None,
            }).collect(),
            limited,
        })
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
    .map_err(Issue::from);
    drop(conn);
    result
}

pub async fn kill(conn_opts: Opts, id: u32) -> Result<(), Issue> {
    let options = OptsBuilder::from_opts(conn_opts)
        .db_name(None::<String>)
        .into();
    let mut control = open(options).await?;
    tokio::time::timeout(
        Duration::from_secs(4),
        control.query_drop(format!("KILL QUERY {id}")),
    )
    .await
    .map_err(|_| IssueCode::CancellationTimeout)?
    .map_err(Issue::from)
}
