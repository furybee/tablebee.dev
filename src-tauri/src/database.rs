use mysql_async::{
    consts::ColumnType, prelude::Queryable, Column, Conn, Opts, OptsBuilder, Row, SslOpts, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::time::Duration;

use crate::connection_tools::{self, SshConfig, SshTunnel};
use crate::issue::{Issue, IssueCode};
use crate::results::{MAX_CELL_BYTES, MAX_ROW_TEXT_BYTES};

const PACKET_LIMIT: usize = 16 * 1024 * 1024;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(8);
const EXPLORER_TIMEOUT: Duration = Duration::from_secs(10);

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

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInput {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub password: String,
    pub database: String,
    pub tls: bool,
    #[serde(default)]
    pub environment: Environment,
    #[serde(default)]
    pub read_only: bool,
    pub ssh: Option<SshConfig>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub session_id: u64,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub tls: bool,
    pub version: String,
    pub environment: Environment,
    pub read_only: bool,
    pub ssh: Option<SshConfig>,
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

pub async fn options(input: &ConnectionInput) -> Result<(Opts, Option<SshTunnel>), Issue> {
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
    let tunnel = match &input.ssh {
        Some(config) => Some(connection_tools::open_tunnel(config, host, input.port).await?),
        None => None,
    };
    let ssl = input.tls.then(|| {
        let ssl = SslOpts::default();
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
        .user(Some(user))
        .pass(Some(input.password.clone()))
        .db_name((!input.database.trim().is_empty()).then(|| input.database.trim().to_owned()))
        .prefer_socket(false)
        .stmt_cache_size(8)
        .max_allowed_packet(Some(PACKET_LIMIT))
        .ssl_opts(ssl)
        .into();
    Ok((options, tunnel))
}

pub fn version(connection: &Conn) -> String {
    let (major, minor, patch) = connection.server_version();
    format!("{major}.{minor}.{patch}")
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

pub fn column_info(column: &Column) -> ColumnInfo {
    ColumnInfo {
        name: column.name_str().into_owned(),
        kind: format!("{:?}", column.column_type())
            .trim_start_matches("MYSQL_TYPE_")
            .into(),
    }
}

pub fn preview_row(row: Row, columns: &[Column]) -> (Vec<Option<String>>, bool) {
    let mut remaining = MAX_ROW_TEXT_BYTES;
    let mut shortened = false;
    let values = row
        .unwrap()
        .into_iter()
        .zip(columns)
        .map(|(value, column)| {
            let text = match value {
                Value::NULL => return None,
                Value::Bytes(bytes) if is_binary(column) => {
                    let shown = bytes.len().min(24).min(remaining.saturating_sub(2) / 2);
                    shortened |= shown < bytes.len();
                    let mut text = String::with_capacity(shown * 2 + 5);
                    text.push_str("0x");
                    for byte in &bytes[..shown] {
                        let _ = write!(text, "{byte:02x}");
                    }
                    if shown < bytes.len() {
                        text.push('…');
                    }
                    remaining = remaining.saturating_sub(text.len());
                    return Some(text);
                }
                Value::Bytes(bytes) => {
                    let budget = MAX_CELL_BYTES.min(remaining);
                    let mut end = bytes.len().min(budget);
                    if end < bytes.len() {
                        while end > 0 && bytes[end] & 0b1100_0000 == 0b1000_0000 {
                            end -= 1;
                        }
                    }
                    let mut text = String::from_utf8_lossy(&bytes[..end]).into_owned();
                    if end < bytes.len() {
                        text.push('…');
                        shortened = true;
                    }
                    remaining = remaining.saturating_sub(text.len());
                    return Some(text);
                }
                // COM_QUERY normally receives Bytes or NULL. These variants also
                // keep their exact display representation if a driver uses them.
                Value::Int(number) => number.to_string(),
                Value::UInt(number) => number.to_string(),
                Value::Float(number) => number.to_string(),
                Value::Double(number) => number.to_string(),
                other => other.as_sql(true).trim_matches('\'').into(),
            };
            if text.len() > remaining {
                shortened = true;
                return Some("…".into());
            }
            remaining -= text.len();
            Some(text)
        })
        .collect();
    (values, shortened)
}

pub(crate) fn is_binary(column: &Column) -> bool {
    use ColumnType::*;
    column.character_set() == 63
        && matches!(
            column.column_type(),
            MYSQL_TYPE_STRING
                | MYSQL_TYPE_VAR_STRING
                | MYSQL_TYPE_VARCHAR
                | MYSQL_TYPE_BLOB
                | MYSQL_TYPE_TINY_BLOB
                | MYSQL_TYPE_MEDIUM_BLOB
                | MYSQL_TYPE_LONG_BLOB
                | MYSQL_TYPE_BIT
                | MYSQL_TYPE_GEOMETRY
        )
}
