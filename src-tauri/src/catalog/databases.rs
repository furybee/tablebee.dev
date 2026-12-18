use std::{collections::BTreeSet, time::Instant};

use mysql_async::{prelude::Queryable, Conn};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_postgres::Client;

use super::{identifier, DdlOutcome, METADATA_TIMEOUT};
use crate::{
    database::{postgres, DatabaseEngine},
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

#[derive(Deserialize, JsonSchema)]
pub struct NewDatabase {
    name: String,
    encoding: Option<String>,
    collation: Option<String>,
}

#[derive(Default, Serialize)]
pub struct DatabaseOptions {
    encodings: BTreeSet<String>,
    collations: Vec<Collation>,
}

#[derive(Serialize)]
struct Collation {
    name: String,
    encoding: Option<String>,
}

impl DatabaseOptions {
    fn validate(&self, database: &NewDatabase) -> Result<(), Issue> {
        if database
            .encoding
            .as_ref()
            .is_some_and(|encoding| !self.encodings.contains(encoding))
            || database.collation.as_ref().is_some_and(|name| {
                !self.collations.iter().any(|collation| {
                    &collation.name == name
                        && match (&collation.encoding, &database.encoding) {
                            (Some(required), Some(encoding)) => required == encoding,
                            _ => true,
                        }
                })
            })
        {
            return Err(IssueCode::InvalidDatabaseOptions.into());
        }
        Ok(())
    }
}

pub async fn database_options(state: &Workspace, session: u64) -> Result<DatabaseOptions, Issue> {
    tokio::time::timeout(METADATA_TIMEOUT, async {
        match state.engine(session)? {
            DatabaseEngine::Mysql => mysql_options(&mut state.open_active(session).await?).await,
            DatabaseEngine::Postgres => {
                postgres_options(&state.open_postgres(session).await?.client).await
            }
            DatabaseEngine::SingleStore => Ok(DatabaseOptions::default()),
            DatabaseEngine::Sqlite => Err(IssueCode::DatabaseCreationUnavailable.into()),
        }
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

async fn mysql_options(conn: &mut Conn) -> Result<DatabaseOptions, Issue> {
    let rows: Vec<(String, String)> = conn
        .query("SELECT COLLATION_NAME, CHARACTER_SET_NAME FROM information_schema.COLLATIONS ORDER BY COLLATION_NAME")
        .await?;
    let encodings = rows.iter().map(|(_, encoding)| encoding.clone()).collect();
    let collations = rows
        .into_iter()
        .map(|(name, encoding)| Collation {
            name,
            encoding: Some(encoding),
        })
        .collect();
    Ok(DatabaseOptions {
        encodings,
        collations,
    })
}

async fn postgres_options(client: &Client) -> Result<DatabaseOptions, Issue> {
    let rows = client
        .query(
            "SELECT DISTINCT collcollate::text AS name,
                    CASE WHEN collencoding >= 0 THEN pg_catalog.pg_encoding_to_char(collencoding)::text END AS encoding
             FROM pg_catalog.pg_collation
             WHERE collprovider = 'c' AND collcollate = collctype
             ORDER BY 1, 2",
            &[],
        )
        .await?;
    let collations: Vec<_> = rows
        .into_iter()
        .map(|row| Collation {
            name: row.get(0),
            encoding: row.get(1),
        })
        .collect();
    let rows = client
        .query(
            "SELECT DISTINCT pg_catalog.pg_encoding_to_char(encoding)::text FROM pg_catalog.pg_database",
            &[],
        )
        .await?;
    let encodings = rows
        .iter()
        .map(|row| row.get::<_, String>(0))
        .chain(
            collations
                .iter()
                .filter_map(|collation| collation.encoding.clone()),
        )
        .chain(["SQL_ASCII".into(), "UTF8".into()])
        .collect();
    Ok(DatabaseOptions {
        encodings,
        collations,
    })
}

pub async fn prepare_database(
    state: &Workspace,
    session: u64,
    database: &NewDatabase,
) -> Result<String, Issue> {
    let plan = plan_database(state, session, database).await?;
    Ok(plan.sql)
}

pub async fn create_database(
    state: &Workspace,
    session: u64,
    database: NewDatabase,
    reviewed_sql: Option<&str>,
) -> Result<DdlOutcome, Issue> {
    let _operation = state.begin_write(session)?;
    let plan = plan_database(state, session, &database).await?;
    if reviewed_sql.is_some_and(|sql| sql != plan.sql) {
        return Err(IssueCode::McpReview.into());
    }
    let started = Instant::now();
    let issue = match plan.connection {
        Connection::Mysql(mut conn) => conn.query_drop(&plan.sql).await.err().map(Issue::from),
        Connection::Postgres(conn) => conn
            .client
            .execute(&plan.sql, &[])
            .await
            .err()
            .map(Issue::from),
    };
    Ok(DdlOutcome {
        sql: plan.sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
        issue,
    })
}

enum Connection {
    Mysql(Conn),
    Postgres(postgres::Connection),
}

struct Plan {
    sql: String,
    connection: Connection,
}

async fn plan_database(
    state: &Workspace,
    session: u64,
    database: &NewDatabase,
) -> Result<Plan, Issue> {
    tokio::time::timeout(
        METADATA_TIMEOUT,
        build_database_plan(state, session, database),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

async fn build_database_plan(
    state: &Workspace,
    session: u64,
    database: &NewDatabase,
) -> Result<Plan, Issue> {
    let engine = state.engine(session)?;
    let name = database.name.trim();
    if name.is_empty()
        || name.chars().any(char::is_control)
        || if engine == DatabaseEngine::Postgres {
            name.len() > 63
        } else {
            name.chars().count() > 64 || name.contains(['.', '/', '\\'])
        }
    {
        return Err(IssueCode::InvalidDatabaseName.into());
    }
    if engine == DatabaseEngine::SingleStore
        && (name.as_bytes()[0].is_ascii_digit()
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
    {
        return Err(IssueCode::InvalidSingleStoreDatabaseName.into());
    }
    let custom = database.encoding.is_some() || database.collation.is_some();
    let (sql, connection) = match engine {
        DatabaseEngine::Mysql | DatabaseEngine::SingleStore => {
            if custom && engine != DatabaseEngine::Mysql {
                return Err(IssueCode::InvalidDatabaseOptions.into());
            }
            let mut conn = state.open_active(session).await?;
            let mut sql = format!("CREATE DATABASE {}", identifier(name));
            if custom {
                mysql_options(&mut conn).await?.validate(database)?;
                if let Some(encoding) = &database.encoding {
                    sql.push_str(&format!(" CHARACTER SET {}", identifier(encoding)));
                }
                if let Some(collation) = &database.collation {
                    sql.push_str(&format!(" COLLATE {}", identifier(collation)));
                }
            }
            (sql, Connection::Mysql(conn))
        }
        DatabaseEngine::Postgres => {
            let conn = state.open_postgres(session).await?;
            let mut sql = format!("CREATE DATABASE {}", postgres::identifier(name));
            if custom {
                postgres_options(&conn.client).await?.validate(database)?;
                sql.push_str(" TEMPLATE template0");
                if let Some(encoding) = &database.encoding {
                    sql.push_str(&format!(" ENCODING {}", postgres_literal(encoding)));
                }
                if let Some(collation) = &database.collation {
                    let supports_providers: bool = conn
                        .client
                        .query_one(
                            "SELECT current_setting('server_version_num')::integer >= 150000",
                            &[],
                        )
                        .await?
                        .get(0);
                    if supports_providers {
                        sql.push_str(" LOCALE_PROVIDER libc");
                    }
                    let locale = postgres_literal(collation);
                    sql.push_str(&format!(" LC_COLLATE {locale} LC_CTYPE {locale}"));
                }
            }
            (sql, Connection::Postgres(conn))
        }
        DatabaseEngine::Sqlite => return Err(IssueCode::DatabaseCreationUnavailable.into()),
    };
    Ok(Plan { sql, connection })
}

fn postgres_literal(value: &str) -> String {
    format!("E'{}'", value.replace('\\', "\\\\").replace('\'', "''"))
}
