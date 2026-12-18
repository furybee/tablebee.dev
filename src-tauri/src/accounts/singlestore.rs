use std::collections::{BTreeMap, BTreeSet};

use mysql_async::{
    prelude::{FromRow, Queryable},
    Conn,
};

use super::{
    account_list,
    edits::execute_statements,
    planning::{account_sql, quote, valid_account, Statement},
    validate_grants, validate_password, Account, AccountDetail, AccountEdit, AccountList,
    AccountOptions, AccountOutcome, GrantEdit, Privilege, Resources, GRANT_OPTION,
};
use crate::{
    catalog,
    issue::{Issue, IssueCode},
};

pub(super) const RIGHTS: &[Privilege] = privileges![
    "SELECT", "", "data", true;
    "INSERT", "", "data", true;
    "UPDATE", "", "data", true;
    "DELETE", "", "data", true;
    "CREATE", "", "structure", true;
    "ALTER", "", "structure", true;
    "DROP", "", "structure", true;
    "INDEX", "", "structure", true;
    "CREATE VIEW", "", "routines", true;
    "SHOW VIEW", "", "routines", true;
    "CREATE ROUTINE", "", "routines", true;
    "ALTER ROUTINE", "", "routines", true;
    "EXECUTE", "", "routines", true;
    "CREATE TEMPORARY TABLES", "", "data", true;
    "LOCK TABLES", "", "data", true;
    "SHOW METADATA", "", "server", true;
    "CREATE USER", "", "server", false;
    "PROCESS", "", "server", false;
    "RELOAD", "", "server", false;
    "GRANT OPTION", "", "delegation", true;
];

// SingleStore's RBAC information schema views do not accept every statement
// through the prepared-statement protocol. Bind metadata reads through the
// same escaped text protocol used for SingleStore query plans.
pub(super) async fn select<T: FromRow + Send + 'static>(
    conn: &mut Conn,
    sql: &str,
    values: impl IntoIterator<Item = (&'static str, String)>,
) -> Result<Vec<T>, Issue> {
    let no_backslash = crate::query_tools::no_backslash(conn).await?;
    let bindings = values
        .into_iter()
        .map(|(key, value)| (key.to_owned(), Some(value)))
        .collect();
    let sql = crate::query_tools::bind_text(sql, &bindings, no_backslash)?;
    Ok(conn.query(sql).await?)
}

pub(super) fn grantee(account: &Account) -> String {
    // Information schema represents the user and hostname verbatim.
    format!("'{}'@'{}'", account.user, account.host)
}

pub(super) async fn list(conn: &mut Conn, search: &str, page: u32) -> Result<AccountList, Issue> {
    let sql = format!(
        "SELECT USER, HOST FROM information_schema.USERS WHERE IS_DELETED = 0
         AND (LOCATE(LOWER(:search), LOWER(USER)) > 0 OR LOCATE(LOWER(:search), LOWER(HOST)) > 0)
         ORDER BY USER, HOST LIMIT 51 OFFSET {}",
        u64::from(page) * 50,
    );
    let rows: Vec<(String, String)> = select(conn, &sql, [("search", search.to_owned())]).await?;
    Ok(account_list(
        rows.into_iter()
            .map(|(user, host)| Account { user, host })
            .collect(),
        50,
        RIGHTS,
    ))
}

type GrantRecords = (BTreeSet<String>, BTreeMap<String, BTreeSet<String>>);

async fn direct_grants(conn: &mut Conn, account: &Account) -> Result<GrantRecords, Issue> {
    let grantee = grantee(account);
    let at_server: Vec<(String, String)> = select(conn,
        "SELECT PRIVILEGE_TYPE, IS_GRANTABLE FROM information_schema.USER_PRIVILEGES WHERE BINARY GRANTEE = BINARY :grantee",
        [("grantee", grantee.clone())],
    ).await?;
    let at_db: Vec<(String, String, String)> = select(conn,
        "SELECT TABLE_SCHEMA, PRIVILEGE_TYPE, IS_GRANTABLE FROM information_schema.SCHEMA_PRIVILEGES
         WHERE BINARY GRANTEE = BINARY :grantee LIMIT 2001",
        [("grantee", grantee)],
    ).await?;
    if at_db.len() > 2000 {
        return Err(IssueCode::AccountGrantLimit.into());
    }
    let mut global = BTreeSet::new();
    let mut schemas: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, grantable) in at_server {
        add_grant(&mut global, name, grantable == "YES");
    }
    for (db, name, grantable) in at_db {
        add_grant(schemas.entry(db).or_default(), name, grantable == "YES");
    }
    Ok((global, schemas))
}

fn add_grant(target: &mut BTreeSet<String>, name: String, grantable: bool) {
    if RIGHTS.iter().any(|privilege| privilege.name == name) {
        target.insert(name);
    }
    if grantable {
        target.insert(GRANT_OPTION.into());
    }
}

pub(super) async fn detail(conn: &mut Conn, account: &Account) -> Result<AccountDetail, Issue> {
    let mut rows: Vec<(String, Option<String>)> = select(
        conn,
        "SELECT TYPE, ACCOUNT_STATUS FROM information_schema.USERS
         WHERE BINARY USER = BINARY :user AND HOST = :host AND IS_DELETED = 0 LIMIT 1",
        [
            ("user", account.user.clone()),
            ("host", account.host.clone()),
        ],
    )
    .await?;
    let (plugin, status) = rows.pop().ok_or(IssueCode::AccountUnavailable)?;
    let (global, schemas) = direct_grants(conn, account).await?;
    Ok(AccountDetail {
        plugin,
        options: AccountOptions {
            locked: status.as_deref() == Some("LOCKED"),
            resources: Resources::default(),
        },
        global,
        schemas,
        patterns: Vec::new(),
    })
}

pub(super) async fn role_detail(conn: &mut Conn, role: &str) -> Result<AccountDetail, Issue> {
    let rows: Vec<(String, String)> = select(
        conn,
        "SELECT `DATABASE`, PRIVILEGES FROM information_schema.ROLE_PRIVILEGES
         WHERE BINARY `ROLE` = BINARY :role AND `TABLE` = '*' LIMIT 2001",
        [("role", role.to_owned())],
    )
    .await?;
    if rows.len() > 2000 {
        return Err(IssueCode::AccountGrantLimit.into());
    }
    let mut global = BTreeSet::new();
    let mut schemas: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (db, names) in rows {
        let target = if db == "*" {
            &mut global
        } else {
            schemas.entry(db).or_default()
        };
        for name in names.split(',').map(str::trim) {
            add_grant(target, name.to_owned(), false);
        }
    }
    Ok(AccountDetail {
        plugin: String::new(),
        options: AccountOptions {
            locked: true,
            resources: Resources::default(),
        },
        global,
        schemas,
        patterns: Vec::new(),
    })
}

pub(super) async fn plan_grants(
    conn: &mut Conn,
    current: Option<&AccountDetail>,
    grants: &[GrantEdit],
    target: &str,
) -> Result<Vec<Statement>, Issue> {
    validate_grants(current, grants, RIGHTS, true)?;
    let mut statements = Vec::new();
    for grant in grants {
        let scope = match &grant.schema {
            Some(schema) => {
                let found: Option<u8> = conn.exec_first(
                    "SELECT 1 FROM information_schema.SCHEMATA WHERE BINARY SCHEMA_NAME = BINARY ?", (schema,),
                ).await?;
                if found.is_none() {
                    return Err(Issue::detail(IssueCode::AccountSchemaUnavailable, schema));
                }
                format!("{}.*", catalog::identifier(schema))
            }
            None => "*.*".into(),
        };
        let add: Vec<_> = grant
            .after
            .difference(&grant.before)
            .filter(|right| right.as_str() != GRANT_OPTION)
            .map(String::as_str)
            .collect();
        let remove: Vec<_> = grant
            .before
            .difference(&grant.after)
            .filter(|right| right.as_str() != GRANT_OPTION)
            .map(String::as_str)
            .collect();
        let grant_option = grant.after.contains(GRANT_OPTION);
        if grant.before.contains(GRANT_OPTION) && !grant_option {
            statements.push(Statement::new(format!(
                "REVOKE GRANT OPTION ON {scope} FROM {target}"
            )));
        }
        if !remove.is_empty() {
            statements.push(Statement::new(format!(
                "REVOKE {} ON {scope} FROM {target}",
                remove.join(", ")
            )));
        }
        if !add.is_empty() || (grant_option && !grant.before.contains(GRANT_OPTION)) {
            let rights = if add.is_empty() {
                "USAGE".into()
            } else {
                add.join(", ")
            };
            let option = if grant_option {
                " WITH GRANT OPTION"
            } else {
                ""
            };
            statements.push(Statement::new(format!(
                "GRANT {rights} ON {scope} TO {target}{option}"
            )));
        }
    }
    Ok(statements)
}

pub(super) async fn edit(conn: &mut Conn, edit: AccountEdit) -> Result<AccountOutcome, Issue> {
    let no_backslash = crate::query_tools::no_backslash(conn).await?;
    match edit {
        AccountEdit::Delete { account } => {
            detail(conn, &account).await?;
            let mut statement =
                Statement::new(format!("DROP USER {}", account_sql(&account, no_backslash)));
            statement.identity = Some(None);
            Ok(execute_statements(conn, Some(account), vec![statement]).await)
        }
        AccountEdit::Save {
            original,
            account,
            password,
            before,
            options,
            grants,
        } => {
            if (!valid_account(&account) && original.as_ref() != Some(&account))
                || original
                    .as_ref()
                    .is_some_and(|original| original != &account)
                || options.resources != Resources::default()
                || before.resources != options.resources
            {
                return Err(IssueCode::InvalidAccount.into());
            }
            validate_password(password.as_deref(), original.is_none())?;
            let target = account_sql(&account, no_backslash);
            let mut statements = Vec::new();
            let current = match original.as_ref() {
                Some(original) => Some(detail(conn, original).await?),
                None => None,
            };
            let previous_lock = current.as_ref().is_some_and(|detail| detail.options.locked);
            if before.locked != options.locked && before.locked != previous_lock {
                return Err(IssueCode::AccountConflict.into());
            }
            if original.is_none() {
                let mut statement = Statement::new(format!("CREATE USER {target}"))
                    .with_authentication(password.as_deref(), None, no_backslash);
                statement.identity = Some(Some(account));
                statements.push(statement);
            } else if let Some(password) = password {
                if current
                    .as_ref()
                    .is_some_and(|detail| detail.plugin != "NATIVE")
                {
                    return Err(IssueCode::InvalidAccount.into());
                }
                statements.push(
                    Statement::new(format!("ALTER USER {target}"))
                        .with_password(" IDENTIFIED BY ", quote(&password, no_backslash)),
                );
            }
            if options.locked != previous_lock {
                let lock = if options.locked { "LOCK" } else { "UNLOCK" };
                statements.push(Statement::new(format!(
                    "ALTER USER {target} ACCOUNT {lock}"
                )));
            }
            statements.extend(plan_grants(conn, current.as_ref(), &grants, &target).await?);
            Ok(execute_statements(conn, original, statements).await)
        }
    }
}
