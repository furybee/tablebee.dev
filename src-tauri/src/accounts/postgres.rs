use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use tokio_postgres::{Client, GenericClient, Transaction};

use super::{
    account_list,
    planning::{quote, Statement},
    validate_grants, validate_password, Account, AccountDetail, AccountEdit, AccountList,
    AccountOptions, AccountOutcome, AccountSchemas, GrantEdit, Privilege, Resources,
    StatementState,
};
use crate::{
    database::postgres::{identifier, Connection},
    issue::{Issue, IssueCode},
};

pub(super) const RIGHTS: &[Privilege] = privileges![
    "CREATEDB", "", "server", false;
    "CREATEROLE", "", "server", false;
    "USAGE", "", "data", true;
    "CREATE", "", "structure", true;
];

pub(super) fn name(account: &Account) -> Result<String, Issue> {
    if !account.host.is_empty()
        || account.user.trim().is_empty()
        || account.user.len() > 63
        || account.user.chars().any(char::is_control)
    {
        return Err(IssueCode::InvalidAccount.into());
    }
    Ok(identifier(&account.user))
}

pub(super) async fn list(client: &Client, search: &str, page: u32) -> Result<AccountList, Issue> {
    let offset = i64::from(page) * 50;
    let rows = client
        .query(
            "SELECT rolname::text FROM pg_catalog.pg_roles
         WHERE left(rolname, 3) <> 'pg_' AND pg_catalog.strpos(lower(rolname), lower($1)) > 0
         ORDER BY rolname LIMIT 51 OFFSET $2",
            &[&search, &offset],
        )
        .await?;
    Ok(account_list(
        rows.into_iter()
            .map(|row| Account {
                user: row.get(0),
                host: String::new(),
            })
            .collect(),
        50,
        RIGHTS,
    ))
}

pub(super) async fn schemas(client: &Client) -> Result<AccountSchemas, Issue> {
    let mut names: Vec<_> = client
        .query(
            "SELECT nspname::text FROM pg_catalog.pg_namespace
         WHERE left(nspname, 3) <> 'pg_' AND nspname <> 'information_schema'
         ORDER BY nspname LIMIT 501",
            &[],
        )
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect();
    let limited = names.len() > 500;
    names.truncate(500);
    Ok(AccountSchemas { names, limited })
}

pub(super) async fn detail(
    client: &(impl GenericClient + Sync),
    account: &Account,
) -> Result<AccountDetail, Issue> {
    name(account)?;
    let role = client.query_opt(
        "SELECT oid, rolcanlogin, rolcreatedb, rolcreaterole FROM pg_catalog.pg_roles WHERE rolname = $1",
        &[&account.user],
    ).await?.ok_or(IssueCode::AccountUnavailable)?;
    let oid: u32 = role.get(0);
    let mut global = BTreeSet::new();
    if role.get::<_, bool>(2) {
        global.insert("CREATEDB".into());
    }
    if role.get::<_, bool>(3) {
        global.insert("CREATEROLE".into());
    }
    let rows = client.query(
        "SELECT n.nspname::text, acl.privilege_type
         FROM pg_catalog.pg_namespace n, pg_catalog.aclexplode(n.nspacl) acl
         WHERE acl.grantee = $1 AND left(n.nspname, 3) <> 'pg_' AND n.nspname <> 'information_schema'
         ORDER BY n.nspname LIMIT 2001", &[&oid],
    ).await?;
    if rows.len() > 2000 {
        return Err(IssueCode::AccountGrantLimit.into());
    }
    let mut schemas: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows {
        schemas.entry(row.get(0)).or_default().insert(row.get(1));
    }
    Ok(AccountDetail {
        plugin: String::new(),
        options: AccountOptions {
            locked: !role.get::<_, bool>(1),
            resources: Resources::default(),
        },
        global,
        schemas,
        patterns: Vec::new(),
    })
}

pub(super) fn plan_grants(
    grants: &[GrantEdit],
    current: Option<&AccountDetail>,
    target: &str,
) -> Result<Vec<Statement>, Issue> {
    validate_grants(current, grants, RIGHTS, false)?;
    let mut statements = Vec::new();
    for grant in grants {
        if let Some(schema) = &grant.schema {
            let schema = identifier(schema);
            let add: Vec<_> = grant
                .after
                .difference(&grant.before)
                .map(String::as_str)
                .collect();
            let remove: Vec<_> = grant
                .before
                .difference(&grant.after)
                .map(String::as_str)
                .collect();
            if !remove.is_empty() {
                statements.push(Statement::new(format!(
                    "REVOKE {} ON SCHEMA {schema} FROM {target}",
                    remove.join(", ")
                )));
            }
            if !add.is_empty() {
                statements.push(Statement::new(format!(
                    "GRANT {} ON SCHEMA {schema} TO {target}",
                    add.join(", ")
                )));
            }
        } else {
            let options = grant
                .after
                .difference(&grant.before)
                .cloned()
                .chain(
                    grant
                        .before
                        .difference(&grant.after)
                        .map(|name| format!("NO{name}")),
                )
                .collect::<Vec<_>>();
            if !options.is_empty() {
                statements.push(Statement::new(format!(
                    "ALTER ROLE {target} {}",
                    options.join(" ")
                )));
            }
        }
    }
    Ok(statements)
}

pub(super) async fn run(
    tx: Transaction<'_>,
    original: Option<Account>,
    saved: Option<Account>,
    statements: Vec<Statement>,
) -> Result<AccountOutcome, Issue> {
    let mut entries = Vec::new();
    for statement in statements {
        let start = Instant::now();
        let result = tx.batch_execute(&statement.sql).await;
        let elapsed = start.elapsed().as_millis() as u64;
        if let Err(error) = result {
            let failure = if statement.password_literal.is_some() {
                Issue::detail(
                    IssueCode::AccountPasswordRejected,
                    error.code().map_or("—", |code| code.code()),
                )
            } else {
                error.into()
            };
            tx.rollback().await?;
            let mut journal: Vec<_> = entries
                .into_iter()
                .map(|(entry, elapsed): (Statement, u64)| {
                    entry.into_journal_entry(elapsed, StatementState::RolledBack)
                })
                .collect();
            journal.push(statement.into_journal_entry(elapsed, StatementState::Error));
            return Ok(AccountOutcome {
                account: original,
                completed: 0,
                failure: Some(failure),
                journal,
            });
        }
        entries.push((statement, elapsed));
    }
    tx.commit().await.map_err(|error| {
        if error.as_db_error().is_some() {
            Issue::from(error)
        } else {
            Issue::from(IssueCode::AccountOutcomeUnknown)
        }
    })?;
    let journal = entries
        .into_iter()
        .map(|(entry, elapsed)| entry.into_journal_entry(elapsed, StatementState::Complete))
        .collect::<Vec<_>>();
    Ok(AccountOutcome {
        account: saved,
        completed: journal.len(),
        failure: None,
        journal,
    })
}

pub(super) async fn edit(mut conn: Connection, edit: AccountEdit) -> Result<AccountOutcome, Issue> {
    let tx = conn.client.transaction().await?;
    tx.batch_execute("SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '4s'")
        .await?;
    match edit {
        AccountEdit::Delete { account } => {
            let target = name(&account)?;
            detail(&tx, &account).await?;
            run(
                tx,
                Some(account),
                None,
                vec![Statement::new(format!("DROP ROLE {target}"))],
            )
            .await
        }
        AccountEdit::Save {
            original,
            account,
            password,
            before,
            options,
            grants,
        } => {
            let target = name(&account)?;
            validate_password(password.as_deref(), original.is_none())?;
            if options.resources != Resources::default() || before.resources != options.resources {
                return Err(IssueCode::InvalidAccount.into());
            }
            let current = match &original {
                Some(original) => Some(detail(&tx, original).await?),
                None => None,
            };
            if before.locked != options.locked
                && current
                    .as_ref()
                    .is_some_and(|detail| detail.options != before)
            {
                return Err(IssueCode::AccountConflict.into());
            }
            let mut statements = Vec::new();
            if let Some(source) = original.as_ref().filter(|source| *source != &account) {
                statements.push(Statement::new(format!(
                    "ALTER ROLE {} RENAME TO {target}",
                    name(source)?
                )));
            }
            let creating = original.is_none();
            if creating || password.is_some() || before.locked != options.locked {
                let command = if creating { "CREATE" } else { "ALTER" };
                let login = if options.locked { "NOLOGIN" } else { "LOGIN" };
                let mut statement = Statement::new(format!("{command} ROLE {target}"));
                if creating || before.locked != options.locked {
                    statement.sql.push_str(&format!(" {login}"));
                }
                if let Some(password) = password {
                    statement = statement
                        .with_password(" PASSWORD ", format!("E{}", quote(&password, false)));
                }
                statements.push(statement);
            }
            statements.extend(plan_grants(&grants, current.as_ref(), &target)?);
            run(tx, original, Some(account), statements).await
        }
    }
}
