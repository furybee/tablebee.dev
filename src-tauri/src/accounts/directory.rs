use std::collections::{BTreeMap, BTreeSet};

use mysql_async::{prelude::Queryable, Conn, OptsBuilder};

use super::{
    Account, AccountDetail, AccountList, AccountOptions, AccountSchemas, PatternGrant,
    PrivilegeInfo, Resources, DEADLINE, PRIVILEGES,
};
use crate::{
    database,
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

const PAGE_SIZE: u32 = 50;

pub(super) async fn open(state: &Workspace, session_id: u64) -> Result<Conn, Issue> {
    let opts = OptsBuilder::from_opts(state.options(session_id)?).db_name(None::<String>);
    database::open(opts.into()).await
}

fn privileges_sql(schema: bool) -> String {
    let fields = PRIVILEGES
        .iter()
        .filter(|privilege| !schema || privilege.schema)
        .map(|privilege| format!("IF({} = 'Y', '{}', NULL)", privilege.column, privilege.name))
        .collect::<Vec<_>>();
    format!("CONCAT_WS(',', {})", fields.join(", "))
}

fn parse_privileges(csv: &str) -> BTreeSet<String> {
    csv.split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn schema_name(pattern: &str, partial_revokes: bool) -> Option<String> {
    if partial_revokes {
        return Some(pattern.to_owned());
    }
    let mut name = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => name.push(chars.next()?),
            '%' | '_' => return None,
            _ => name.push(c),
        }
    }
    Some(name)
}

pub(super) async fn partial_revokes(conn: &mut Conn) -> Result<bool, Issue> {
    let value: Option<(String, String)> = conn
        .query_first("SHOW VARIABLES LIKE 'partial_revokes'")
        .await?;
    Ok(value.is_some_and(|(_, value)| value == "ON"))
}

pub async fn list_accounts(
    state: &Workspace,
    session_id: u64,
    search: String,
    page: u32,
) -> Result<AccountList, Issue> {
    if search.len() > 1024 {
        return Err(IssueCode::InvalidAccount.into());
    }
    if state.engine(session_id)? == database::DatabaseEngine::Sqlite {
        return Err(IssueCode::AccountsUnavailable.into());
    }
    if state.engine(session_id)? == database::DatabaseEngine::Postgres {
        let conn = state.open_postgres(session_id).await?;
        return tokio::time::timeout(DEADLINE, super::postgres::list(&conn.client, &search, page))
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    let mut conn = open(state, session_id).await?;
    if state.engine(session_id)? == database::DatabaseEngine::SingleStore {
        return tokio::time::timeout(DEADLINE, super::singlestore::list(&mut conn, &search, page))
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    tokio::time::timeout(DEADLINE, async {
        let result: Result<Vec<(String, String)>, _> = conn
            .exec(
                "SELECT User, Host FROM mysql.user WHERE LOCATE(LOWER(?), LOWER(User)) > 0 \
             OR LOCATE(LOWER(?), LOWER(Host)) > 0 ORDER BY User, Host LIMIT ? OFFSET ?",
                (
                    &search,
                    &search,
                    PAGE_SIZE + 1,
                    u64::from(page) * u64::from(PAGE_SIZE),
                ),
            )
            .await;
        let (mut rows, issue) = match result {
            Ok(rows) => (rows, None),
            Err(mysql_async::Error::Server(error)) if matches!(error.code, 1044 | 1142 | 1143) => {
                (Vec::new(), Some(IssueCode::AccountReadError.into()))
            }
            Err(error) => return Err(error.into()),
        };
        let has_next = rows.len() > PAGE_SIZE as usize;
        rows.truncate(PAGE_SIZE as usize);
        Ok(AccountList {
            accounts: rows
                .into_iter()
                .map(|(user, host)| Account { user, host })
                .collect(),
            has_next,
            issue,
            privileges: PRIVILEGES
                .iter()
                .map(|p| PrivilegeInfo {
                    name: p.name,
                    group: p.group,
                    schema: p.schema,
                })
                .collect(),
        })
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn account_schemas(state: &Workspace, session_id: u64) -> Result<AccountSchemas, Issue> {
    use database::DatabaseEngine::*;
    match state.engine(session_id)? {
        Postgres => {
            let conn = state.open_postgres(session_id).await?;
            return tokio::time::timeout(DEADLINE, super::postgres::schemas(&conn.client))
                .await
                .map_err(|_| IssueCode::ExplorerTimeout)?;
        }
        Sqlite => return Err(IssueCode::AccountsUnavailable.into()),
        _ => {}
    }
    let mut conn = open(state, session_id).await?;
    let mut names: Vec<String> = tokio::time::timeout(
        DEADLINE,
        conn.query(
            "SELECT SCHEMA_NAME FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME LIMIT 501",
        ),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    let limited = names.len() > 500;
    names.truncate(500);
    Ok(AccountSchemas { names, limited })
}

pub(super) async fn detail(
    conn: &mut Conn,
    account: &Account,
    partial: bool,
) -> Result<AccountDetail, Issue> {
    let sql = format!(
        "SELECT plugin, account_locked, max_questions, max_updates, max_connections, max_user_connections, {} \
         FROM mysql.user WHERE BINARY User = BINARY ? AND Host = ?",
        privileges_sql(false)
    );
    let row: Option<(String, String, u32, u32, u32, u32, String)> =
        conn.exec_first(sql, (&account.user, &account.host)).await?;
    let (plugin, locked, queries, updates, connections, simultaneous, global) =
        row.ok_or(IssueCode::AccountUnavailable)?;
    let records: Vec<(String, String)> = conn.exec(
        format!("SELECT Db, {} FROM mysql.db WHERE BINARY User = BINARY ? AND Host = ? ORDER BY Db LIMIT 2001",
            privileges_sql(true)),
        (&account.user, &account.host),
    ).await?;
    if records.len() > 2000 {
        return Err(IssueCode::AccountGrantLimit.into());
    }
    let mut schemas = BTreeMap::new();
    let mut patterns = Vec::new();
    for (pattern, privileges) in records {
        let privileges = parse_privileges(&privileges);
        if let Some(name) = schema_name(&pattern, partial) {
            schemas.insert(name, privileges);
        } else {
            patterns.push(PatternGrant {
                pattern,
                privileges,
            });
        }
    }
    Ok(AccountDetail {
        plugin,
        options: AccountOptions {
            locked: locked == "Y",
            resources: Resources {
                queries,
                updates,
                connections,
                simultaneous,
            },
        },
        global: parse_privileges(&global),
        schemas,
        patterns,
    })
}

pub async fn account_detail(
    state: &Workspace,
    session_id: u64,
    account: Account,
) -> Result<AccountDetail, Issue> {
    use database::DatabaseEngine::*;
    match state.engine(session_id)? {
        Postgres => {
            let conn = state.open_postgres(session_id).await?;
            return tokio::time::timeout(DEADLINE, super::postgres::detail(&conn.client, &account))
                .await
                .map_err(|_| IssueCode::ExplorerTimeout)?;
        }
        Sqlite => return Err(IssueCode::AccountsUnavailable.into()),
        _ => {}
    }
    let mut conn = open(state, session_id).await?;
    if state.engine(session_id)? == SingleStore {
        return tokio::time::timeout(DEADLINE, super::singlestore::detail(&mut conn, &account))
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)?;
    }
    tokio::time::timeout(DEADLINE, async {
        let partial = partial_revokes(&mut conn).await?;
        detail(&mut conn, &account, partial).await
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}
