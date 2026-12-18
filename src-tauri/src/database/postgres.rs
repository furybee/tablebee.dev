use std::{net::Ipv4Addr, time::Duration};

use native_tls::{Certificate, TlsConnector};
use postgres_native_tls::MakeTlsConnector;
use tokio::task::JoinHandle;
use tokio_postgres::{config::SslMode, CancelToken, Client, Config};

use super::{
    ColumnInfo, ConnectionInput, DatabaseObject, ObjectList, CONNECTION_TIMEOUT, EXPLORER_TIMEOUT,
};
use crate::{
    catalog::{Routine, RoutineKind},
    connection_tools::SshTunnel,
    issue::{Issue, IssueCode},
};

pub struct Options {
    config: Config,
    tls: MakeTlsConnector,
}

impl Options {
    pub(crate) fn password(&self) -> Option<&[u8]> {
        self.config.get_password()
    }

    pub async fn new(input: &ConnectionInput, tunnel: Option<&SshTunnel>) -> Result<Self, Issue> {
        let mut config = Config::new();
        config
            .host(input.host.trim().trim_matches(['[', ']']))
            .port(tunnel.map_or(input.port, |tunnel| tunnel.port))
            .user(input.user.trim())
            .password(input.password.as_bytes())
            .dbname(database_name(&input.database))
            .application_name("TableBee")
            .ssl_mode(if input.tls {
                SslMode::Require
            } else {
                SslMode::Disable
            });
        if tunnel.is_some() {
            config.hostaddr(Ipv4Addr::LOCALHOST.into());
        }
        let mut tls = TlsConnector::builder();
        let ca = input
            .tls_ca
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty());
        if let Some(path) = ca.filter(|_| input.tls) {
            let certificate_error =
                |error: &dyn std::fmt::Display| Issue::detail(IssueCode::CertificateFile, error);
            let data = tokio::fs::read(path)
                .await
                .map_err(|error| certificate_error(&error))?;
            if let Ok(cert) = Certificate::from_der(&data) {
                tls.add_root_certificate(cert);
            } else {
                let certificates =
                    pem::parse_many(data).map_err(|error| certificate_error(&error))?;
                if certificates.is_empty() {
                    return Err(IssueCode::CertificateFile.into());
                }
                for certificate in certificates {
                    let cert = Certificate::from_der(certificate.contents())
                        .map_err(|error| certificate_error(&error))?;
                    tls.add_root_certificate(cert);
                }
            }
            tls.disable_built_in_roots(true);
        }
        let connector = tls
            .build()
            .map_err(|error| Issue::detail(IssueCode::PostgresError, error))?;
        Ok(Self {
            config,
            tls: MakeTlsConnector::new(connector),
        })
    }

    pub async fn open(&self) -> Result<Connection, Issue> {
        let (client, connection) =
            tokio::time::timeout(CONNECTION_TIMEOUT, self.config.connect(self.tls.clone()))
                .await
                .map_err(|_| IssueCode::ConnectionTimeout)??;
        let task = tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(Connection { client, task })
    }

    pub async fn cancel(&self, token: CancelToken) -> Result<(), Issue> {
        tokio::time::timeout(Duration::from_secs(4), token.cancel_query(self.tls.clone()))
            .await
            .map_err(|_| IssueCode::CancellationTimeout)?
            .map_err(Issue::from)
    }
}

pub struct Connection {
    pub client: Client,
    task: JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn database_name(database: &str) -> &str {
    match database.trim() {
        "" => "postgres",
        name => name,
    }
}

pub fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub fn preview_row<'a>(
    values: impl Iterator<Item = Option<&'a str>>,
) -> (Vec<Option<String>>, bool) {
    let mut budget = crate::results::MAX_ROW_TEXT_BYTES;
    let mut clipped = false;
    let cells = values
        .map(|value| {
            let value = value?;
            let limit = crate::results::MAX_CELL_BYTES.min(budget);
            let end = value.floor_char_boundary(value.len().min(limit));
            let mut text = value[..end].to_owned();
            if end < value.len() {
                clipped = true;
                text.push('…');
            }
            budget = budget.saturating_sub(text.len());
            Some(text)
        })
        .collect();
    (cells, clipped)
}

pub async fn version(client: &Client) -> Result<String, Issue> {
    Ok(tokio::time::timeout(
        CONNECTION_TIMEOUT,
        client.query_one("SHOW server_version", &[]),
    )
    .await
    .map_err(|_| IssueCode::ConnectionTimeout)??
    .try_get(0)?)
}

pub async fn current_schema(client: &Client) -> Result<String, Issue> {
    let row = tokio::time::timeout(
        CONNECTION_TIMEOUT,
        client.query_one("SELECT pg_catalog.current_schema()::text", &[]),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    Ok(row.try_get::<_, Option<String>>(0)?.unwrap_or_default())
}

pub async fn set_schema(client: &Client, schema: &str) -> Result<(), Issue> {
    let path = identifier(schema);
    tokio::time::timeout(CONNECTION_TIMEOUT, async {
        let row = client.query_opt(
            "SELECT pg_catalog.set_config('search_path', $2, false)
             FROM pg_catalog.pg_namespace WHERE nspname = $1 AND pg_catalog.has_schema_privilege(oid, 'USAGE')",
            &[&schema, &path],
        ).await?;
        row.map(|_| ()).ok_or_else(|| IssueCode::ObjectUnavailable.into())
    }).await.map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn list_objects(client: &Client, schema: Option<&str>) -> Result<ObjectList, Issue> {
    tokio::time::timeout(EXPLORER_TIMEOUT, async {
        let schemas = client.query(
            "SELECT nspname::text FROM pg_catalog.pg_namespace
             WHERE nspname NOT LIKE 'pg_toast%' AND nspname NOT LIKE 'pg_temp_%'
             AND pg_catalog.has_schema_privilege(oid, 'USAGE') ORDER BY nspname LIMIT 501", &[]
        ).await?;
        let objects = client.query(
            "SELECT c.relname::text, CASE c.relkind WHEN 'v' THEN 'VIEW'
             WHEN 'm' THEN 'MATERIALIZED VIEW' WHEN 'f' THEN 'FOREIGN TABLE' ELSE 'BASE TABLE' END
             FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
             WHERE n.nspname = $1 AND c.relkind IN ('r', 'v', 'm', 'p', 'f')
             AND pg_catalog.has_any_column_privilege(c.oid, 'SELECT') ORDER BY c.relname LIMIT 2001",
            &[&schema],
        ).await?;
        let routines = client.query(
            "SELECT p.proname::text, p.prokind = 'p', p.oid::text FROM pg_catalog.pg_proc p
             JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
             WHERE n.nspname = $1 AND p.prokind IN ('f', 'p')
             AND pg_catalog.has_function_privilege(p.oid, 'EXECUTE') ORDER BY p.proname, p.oid LIMIT 2001",
            &[&schema],
        ).await?;
        let limited = schemas.len() > 500 || objects.len() > 2000 || routines.len() > 2000;
        let namespace = schema.unwrap_or_default();
        Ok(ObjectList {
            schemas: schemas.into_iter().take(500).map(|row| row.get(0)).collect(),
            objects: objects.into_iter().take(2000).map(|row| DatabaseObject {
                schema: namespace.into(), name: row.get(0), kind: row.get(1), engine: None, collation: None,
            }).collect(),
            routines: routines.into_iter().take(2000).map(|row| Routine {
                schema: namespace.into(), name: row.get(0), kind: if row.get(1) { RoutineKind::Procedure } else { RoutineKind::Function },
                oid: Some(row.get(2)),
            }).collect(),
            limited,
        })
    }).await.map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn browser_columns(
    client: &Client,
    schema: &str,
    table: &str,
) -> Result<Vec<ColumnInfo>, Issue> {
    let rows = tokio::time::timeout(EXPLORER_TIMEOUT, client.query(
        "SELECT a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod)
         FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid = a.attrelid
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = $1 AND c.relname = $2 AND a.attnum > 0 AND NOT a.attisdropped
         AND pg_catalog.has_column_privilege(c.oid, a.attnum, 'SELECT') ORDER BY a.attnum LIMIT 513", &[&schema, &table],
    )).await.map_err(|_| IssueCode::ExplorerTimeout)??;
    if rows.len() > crate::results::MAX_COLUMNS {
        return Err(IssueCode::ColumnLimit.into());
    }
    Ok(rows
        .into_iter()
        .map(|row| ColumnInfo {
            name: row.get(0),
            kind: row.get(1),
        })
        .collect())
}
