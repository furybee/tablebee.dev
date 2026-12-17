use schemars::JsonSchema;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::time::{Duration, Instant};

use mysql_async::{prelude::Queryable, Conn, OptsBuilder};
use serde::{Deserialize, Serialize};

use crate::database;
use crate::issue::{Issue, IssueCode};
use crate::workspace::Workspace;

const PAGE_SIZE: u32 = 50;
const DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, JsonSchema)]
pub struct Account {
    user: String,
    host: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Resources {
    queries: u32,
    updates: u32,
    connections: u32,
    simultaneous: u32,
}

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize, JsonSchema)]
pub struct AccountOptions {
    locked: bool,
    resources: Resources,
}

struct Privilege {
    name: &'static str,
    column: &'static str,
    group: &'static str,
    schema: bool,
}

macro_rules! privileges {
    ($($name:literal, $column:literal, $group:literal, $schema:literal);+ $(;)?) => {
        &[$(Privilege { name: $name, column: $column, group: $group, schema: $schema }),+]
    };
}

const GRANT_OPTION: &str = "GRANT OPTION";
const PRIVILEGES: &[Privilege] = privileges![
    "SELECT", "Select_priv", "data", true;
    "INSERT", "Insert_priv", "data", true;
    "UPDATE", "Update_priv", "data", true;
    "DELETE", "Delete_priv", "data", true;
    "REFERENCES", "References_priv", "structure", true;
    "CREATE", "Create_priv", "structure", true;
    "ALTER", "Alter_priv", "structure", true;
    "DROP", "Drop_priv", "structure", true;
    "INDEX", "Index_priv", "structure", true;
    "TRIGGER", "Trigger_priv", "structure", true;
    "CREATE VIEW", "Create_view_priv", "routines", true;
    "SHOW VIEW", "Show_view_priv", "routines", true;
    "CREATE ROUTINE", "Create_routine_priv", "routines", true;
    "ALTER ROUTINE", "Alter_routine_priv", "routines", true;
    "EXECUTE", "Execute_priv", "routines", true;
    "EVENT", "Event_priv", "routines", true;
    "CREATE TEMPORARY TABLES", "Create_tmp_table_priv", "data", true;
    "LOCK TABLES", "Lock_tables_priv", "data", true;
    "CREATE USER", "Create_user_priv", "server", false;
    "SHOW DATABASES", "Show_db_priv", "server", false;
    "RELOAD", "Reload_priv", "server", false;
    "PROCESS", "Process_priv", "server", false;
    "FILE", "File_priv", "server", false;
    "SHUTDOWN", "Shutdown_priv", "server", false;
    "SUPER", "Super_priv", "server", false;
    "CREATE TABLESPACE", "Create_tablespace_priv", "server", false;
    "REPLICATION CLIENT", "Repl_client_priv", "server", false;
    "REPLICATION SLAVE", "Repl_slave_priv", "server", false;
    "GRANT OPTION", "Grant_priv", "delegation", true;
];

#[derive(Serialize)]
struct PrivilegeInfo {
    name: &'static str,
    group: &'static str,
    schema: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountList {
    accounts: Vec<Account>,
    has_next: bool,
    privileges: Vec<PrivilegeInfo>,
    issue: Option<Issue>,
}

#[derive(Serialize)]
struct PatternGrant {
    pattern: String,
    privileges: BTreeSet<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDetail {
    plugin: String,
    options: AccountOptions,
    global: BTreeSet<String>,
    schemas: BTreeMap<String, BTreeSet<String>>,
    patterns: Vec<PatternGrant>,
}

#[derive(Serialize)]
pub struct AccountSchemas {
    names: Vec<String>,
    limited: bool,
}

#[derive(Deserialize, JsonSchema, Serialize)]
pub struct GrantEdit {
    schema: Option<String>,
    before: BTreeSet<String>,
    after: BTreeSet<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum AccountEdit {
    Save {
        original: Option<Account>,
        account: Account,
        password: Option<String>,
        before: AccountOptions,
        options: AccountOptions,
        grants: Vec<GrantEdit>,
    },
    Delete {
        account: Account,
    },
}

impl AccountEdit {
    pub fn review(&self) -> serde_json::Value {
        match self {
            Self::Save {
                original,
                account,
                password,
                before,
                options,
                grants,
            } => serde_json::json!({
                "action": "save", "original": original, "account": account, "passwordChanged": password.is_some(),
                "before": before, "options": options, "grants": grants,
            }),
            Self::Delete { account } => {
                serde_json::json!({ "action": "delete", "account": account })
            }
        }
    }
}

#[derive(Serialize)]
pub struct AccountOutcome {
    account: Option<Account>,
    completed: usize,
    failure: Option<Issue>,
    pub journal: Vec<AccountStatement>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatement {
    sql: String,
    elapsed_ms: u64,
    state: StatementState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum StatementState {
    Complete,
    Error,
    Unconfirmed,
}

struct Statement {
    sql: String,
    password_literal: Option<Range<usize>>,
    // Only identity changes affect which account the editor reloads.
    identity: Option<Option<Account>>,
}

impl Statement {
    fn new(sql: String) -> Self {
        Self {
            sql,
            password_literal: None,
            identity: None,
        }
    }

    fn with_authentication(
        mut self,
        password: Option<&str>,
        plugin: Option<&str>,
        no_backslash: bool,
    ) -> Self {
        if let Some(password) = password {
            if let Some(plugin) = plugin {
                let plugin = plugin.replace('`', "``");
                self.sql
                    .push_str(&format!(" IDENTIFIED WITH `{plugin}` BY "));
            } else {
                self.sql.push_str(" IDENTIFIED BY ");
            }
            let start = self.sql.len();
            self.sql.push_str(&quote(password, no_backslash));
            self.password_literal = Some(start..self.sql.len());
        }
        self
    }

    fn into_journal_entry(self, elapsed_ms: u64, state: StatementState) -> AccountStatement {
        let mut sql = self.sql;
        if let Some(range) = self.password_literal {
            sql.replace_range(range, "'[REDACTED]'");
        }
        AccountStatement {
            sql,
            elapsed_ms,
            state,
        }
    }
}

async fn open(state: &Workspace, session_id: u64) -> Result<Conn, Issue> {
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

async fn partial_revokes(conn: &mut Conn) -> Result<bool, Issue> {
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
    let mut conn = open(state, session_id).await?;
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

async fn detail(conn: &mut Conn, account: &Account, partial: bool) -> Result<AccountDetail, Issue> {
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
    let mut conn = open(state, session_id).await?;
    tokio::time::timeout(DEADLINE, async {
        let partial = partial_revokes(&mut conn).await?;
        detail(&mut conn, &account, partial).await
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

fn valid_account(account: &Account) -> bool {
    !account.user.trim().is_empty()
        && account.user.chars().count() <= 32
        && !account.host.trim().is_empty()
        && account.host.chars().count() <= 255
        && !account
            .user
            .chars()
            .chain(account.host.chars())
            .any(char::is_control)
}

fn quote(value: &str, no_backslash: bool) -> String {
    let value = value.replace('\'', "''");
    let value = if no_backslash {
        value
    } else {
        value.replace('\\', "\\\\")
    };
    format!("'{value}'")
}

fn account_sql(account: &Account, no_backslash: bool) -> String {
    format!(
        "{}@{}",
        quote(&account.user, no_backslash),
        quote(&account.host, no_backslash)
    )
}

fn schema_sql(name: &str, partial: bool) -> String {
    let name = if partial {
        name.to_owned()
    } else {
        name.replace('\\', "\\\\")
            .replace('_', "\\_")
            .replace('%', "\\%")
    };
    format!("`{}`.*", name.replace('`', "``"))
}

fn options_sql(options: &AccountOptions, before: Option<&AccountOptions>) -> String {
    let mut sql = String::new();
    let resources = &options.resources;
    let values = [
        (
            "MAX_QUERIES_PER_HOUR",
            resources.queries,
            before.map(|b| b.resources.queries),
        ),
        (
            "MAX_UPDATES_PER_HOUR",
            resources.updates,
            before.map(|b| b.resources.updates),
        ),
        (
            "MAX_CONNECTIONS_PER_HOUR",
            resources.connections,
            before.map(|b| b.resources.connections),
        ),
        (
            "MAX_USER_CONNECTIONS",
            resources.simultaneous,
            before.map(|b| b.resources.simultaneous),
        ),
    ];
    let resources: Vec<_> = values
        .into_iter()
        .filter(|(_, value, previous)| *previous != Some(*value))
        .map(|(name, value, _)| format!("{name} {value}"))
        .collect();
    if !resources.is_empty() {
        sql.push_str(" WITH ");
        sql.push_str(&resources.join(" "));
    }
    if before.is_none_or(|previous| previous.locked != options.locked) {
        sql.push_str(if options.locked {
            " ACCOUNT LOCK"
        } else {
            " ACCOUNT UNLOCK"
        });
    }
    sql
}

fn privilege_list<'a>(items: impl Iterator<Item = &'a String>) -> String {
    items
        .filter(|name| name.as_str() != GRANT_OPTION)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn plan_grants(statements: &mut Vec<Statement>, edit: &GrantEdit, to: &str, partial: bool) {
    let scope = edit
        .schema
        .as_deref()
        .map_or_else(|| "*.*".to_owned(), |schema| schema_sql(schema, partial));
    let before_option = edit.before.contains(GRANT_OPTION);
    let after_option = edit.after.contains(GRANT_OPTION);

    if before_option && !after_option {
        statements.push(Statement::new(format!(
            "REVOKE GRANT OPTION ON {scope} FROM {to}"
        )));
    }
    let remove = privilege_list(edit.before.difference(&edit.after));
    if !remove.is_empty() {
        statements.push(Statement::new(format!(
            "REVOKE {remove} ON {scope} FROM {to}"
        )));
    }
    let add = privilege_list(edit.after.difference(&edit.before));
    if !before_option && after_option {
        let rights = if add.is_empty() { "USAGE" } else { &add };
        statements.push(Statement::new(format!(
            "GRANT {rights} ON {scope} TO {to} WITH GRANT OPTION"
        )));
    } else if !add.is_empty() {
        statements.push(Statement::new(format!("GRANT {add} ON {scope} TO {to}")));
    }
}

async fn plan(
    conn: &mut Conn,
    edit: AccountEdit,
) -> Result<(Option<Account>, Vec<Statement>), Issue> {
    let mode: Option<String> = conn.query_first("SELECT @@SESSION.sql_mode").await?;
    let no_backslash = mode
        .as_deref()
        .is_some_and(|mode| mode.split(',').any(|mode| mode == "NO_BACKSLASH_ESCAPES"));
    let partial = partial_revokes(conn).await?;
    let AccountEdit::Save {
        original,
        account,
        password,
        before,
        options,
        grants,
    } = edit
    else {
        let AccountEdit::Delete { account } = edit else {
            unreachable!()
        };
        detail(conn, &account, partial).await?;
        let mut statement =
            Statement::new(format!("DROP USER {}", account_sql(&account, no_backslash)));
        statement.identity = Some(None);
        return Ok((Some(account), vec![statement]));
    };

    let creating = original.is_none();
    if (original.as_ref() != Some(&account) && !valid_account(&account))
        || password.as_ref().is_some_and(|password| {
            password.is_empty() || password.len() > 4096 || password.contains('\0')
        })
        || (creating && password.is_none())
        || grants.len() > 500
    {
        return Err(IssueCode::InvalidAccount.into());
    }

    let current = match &original {
        Some(original) => Some(detail(conn, original, partial).await?),
        None => None,
    };
    if before != options
        && current
            .as_ref()
            .is_some_and(|current| current.options != before)
    {
        return Err(IssueCode::AccountConflict.into());
    }

    let empty = BTreeSet::new();
    let mut scopes = BTreeSet::new();
    for grant in &grants {
        let schema = grant.schema.as_deref();
        if !scopes.insert(schema)
            || grant.before.union(&grant.after).any(|right| {
                !PRIVILEGES
                    .iter()
                    .any(|p| p.name == right && (schema.is_none() || p.schema))
            })
        {
            return Err(IssueCode::InvalidAccountGrant.into());
        }
        let existing = current
            .as_ref()
            .and_then(|current| match schema {
                None => Some(&current.global),
                Some(schema) => current.schemas.get(schema),
            })
            .unwrap_or(&empty);
        if existing != &grant.before {
            return Err(IssueCode::AccountConflict.into());
        }
        if let Some(schema) = schema {
            // Validate newly granted rights against an exact, visible schema.
            if grant.after.difference(&grant.before).next().is_some() {
                let found: Option<u8> = conn.exec_first(
                    "SELECT 1 FROM information_schema.SCHEMATA WHERE BINARY SCHEMA_NAME = BINARY ?",
                    (schema,),
                ).await?;
                if found.is_none() {
                    return Err(Issue::detail(IssueCode::AccountSchemaUnavailable, schema));
                }
            }
        }
    }

    let to = account_sql(&account, no_backslash);
    let mut statements = Vec::new();
    if creating {
        let mut statement = Statement::new(format!("CREATE USER {to}")).with_authentication(
            password.as_deref(),
            None,
            no_backslash,
        );
        statement.sql.push_str(&options_sql(&options, None));
        statement.identity = Some(Some(account));
        statements.push(statement);
    } else {
        if let Some(source) = original.as_ref().filter(|original| *original != &account) {
            let mut statement = Statement::new(format!(
                "RENAME USER {} TO {to}",
                account_sql(source, no_backslash)
            ));
            statement.identity = Some(Some(account));
            statements.push(statement);
        }
        if password.is_some() || before != options {
            let plugin = current.as_ref().map(|current| current.plugin.as_str());
            let mut statement = Statement::new(format!("ALTER USER {to}")).with_authentication(
                password.as_deref(),
                plugin,
                no_backslash,
            );
            statement
                .sql
                .push_str(&options_sql(&options, Some(&before)));
            statements.push(statement);
        }
    }
    for grant in &grants {
        plan_grants(&mut statements, grant, &to, partial);
    }
    Ok((original, statements))
}

fn statement_error(error: mysql_async::Error, sensitive: bool) -> Issue {
    if sensitive {
        let code = match error {
            mysql_async::Error::Server(error) if error.code == 1819 => {
                return IssueCode::AccountPasswordPolicy.into()
            }
            mysql_async::Error::Server(error) => error.code.to_string(),
            _ => "—".to_owned(),
        };
        return Issue::detail(IssueCode::AccountPasswordRejected, code);
    }
    error.into()
}

async fn execute(conn: &mut Conn, edit: AccountEdit) -> Result<AccountOutcome, Issue> {
    let (mut account, statements) = tokio::time::timeout(DEADLINE, plan(conn, edit))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
    let mut completed = 0;
    let mut journal = Vec::new();
    let mut failure = None;
    for mut statement in statements {
        let started = Instant::now();
        let result = tokio::time::timeout(DEADLINE, conn.query_drop(&statement.sql)).await;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let state = match result {
            Ok(Ok(())) => {
                completed += 1;
                if let Some(identity) = statement.identity.take() {
                    account = identity;
                }
                StatementState::Complete
            }
            Ok(Err(error @ mysql_async::Error::Server(_))) => {
                failure = Some(statement_error(error, statement.password_literal.is_some()));
                StatementState::Error
            }
            _ => {
                failure = Some(IssueCode::AccountOutcomeUnknown.into());
                StatementState::Unconfirmed
            }
        };
        journal.push(statement.into_journal_entry(elapsed_ms, state));
        if failure.is_some() {
            break;
        }
    }
    Ok(AccountOutcome {
        account,
        completed,
        failure,
        journal,
    })
}

pub async fn edit_account(
    state: &Workspace,
    session_id: u64,
    edit: AccountEdit,
) -> Result<AccountOutcome, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    let mut conn = open(state, session_id).await?;
    execute(&mut conn, edit).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use mysql_async::Opts;

    fn rights(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn options(locked: bool, queries: u32) -> AccountOptions {
        AccountOptions {
            locked,
            resources: Resources {
                queries,
                ..Resources::default()
            },
        }
    }

    fn grant(schema: Option<&str>, before: &[&str], after: &[&str]) -> GrantEdit {
        GrantEdit {
            schema: schema.map(str::to_owned),
            before: rights(before),
            after: rights(after),
        }
    }

    #[tokio::test]
    #[ignore = "requires a disposable MySQL server with an administrative account"]
    async fn manages_accounts_and_exact_schema_grants() {
        let url = std::env::var("TABLEBEE_TEST_MYSQL_URL").expect("MySQL test URL");
        let opts = Opts::from_url(&url).unwrap();
        let mut admin = database::open(opts.clone()).await.unwrap();
        for database in ["bee_admin_exact", "beeXadminXexact"] {
            admin
                .query_drop(format!("CREATE DATABASE {database}"))
                .await
                .unwrap();
            admin
                .query_drop(format!("CREATE TABLE {database}.items (id INT)"))
                .await
                .unwrap();
        }
        let user = Account {
            user: "bee'fixture".into(),
            host: "%".into(),
        };
        let password = "Local'Bee\\Test-2026!";
        let initial = execute(
            &mut admin,
            AccountEdit::Save {
                original: None,
                account: user.clone(),
                password: Some(password.into()),
                before: options(false, 0),
                options: options(false, 12),
                grants: vec![
                    grant(None, &[], &["SHOW DATABASES"]),
                    grant(Some("bee_admin_exact"), &[], &["SELECT"]),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(initial.completed, 3, "{:?}", initial.failure);
        assert_eq!(initial.journal.len(), 3);
        assert!(initial.journal[0]
            .sql
            .starts_with("CREATE USER 'bee''fixture'@'%' IDENTIFIED BY '[REDACTED]'"));
        assert!(initial.journal[1]
            .sql
            .starts_with("GRANT SHOW DATABASES ON *.*"));
        assert!(
            initial.journal[2]
                .sql
                .starts_with("GRANT SELECT ON `bee\\_admin\\_exact`.*")
                || initial.journal[2]
                    .sql
                    .starts_with("GRANT SELECT ON `bee_admin_exact`.*")
        );
        assert!(initial
            .journal
            .iter()
            .all(|entry| matches!(entry.state, StatementState::Complete)));

        let duplicate = execute(
            &mut admin,
            AccountEdit::Save {
                original: None,
                account: user.clone(),
                password: Some(password.into()),
                before: options(false, 0),
                options: options(false, 0),
                grants: vec![grant(None, &[], &["SHOW DATABASES"])],
            },
        )
        .await
        .unwrap();
        assert_eq!(duplicate.completed, 0);
        assert!(duplicate.failure.is_some());
        assert_eq!(duplicate.journal.len(), 1);
        assert!(matches!(duplicate.journal[0].state, StatementState::Error));
        assert!(duplicate.journal[0]
            .sql
            .contains("IDENTIFIED BY '[REDACTED]'"));
        let mut client = database::open(
            OptsBuilder::from_opts(opts.clone())
                .db_name(None::<String>)
                .user(Some(user.user.clone()))
                .pass(Some(password))
                .into(),
        )
        .await
        .unwrap();
        client
            .query_drop("SELECT * FROM bee_admin_exact.items")
            .await
            .unwrap();
        assert!(client
            .query_drop("SELECT * FROM beeXadminXexact.items")
            .await
            .is_err());
        let partial = partial_revokes(&mut admin).await.unwrap();
        let info = detail(&mut admin, &user, partial).await.unwrap();
        assert_eq!(info.global, rights(&["SHOW DATABASES"]));
        assert_eq!(info.schemas["bee_admin_exact"], rights(&["SELECT"]));
        assert_eq!(info.options.resources.queries, 12);
        let plugin = info.plugin;

        let conflict = execute(
            &mut admin,
            AccountEdit::Save {
                original: Some(user.clone()),
                account: user.clone(),
                password: None,
                before: options(false, 0),
                options: options(true, 0),
                grants: vec![],
            },
        )
        .await
        .err()
        .unwrap();
        assert!(matches!(conflict.code, IssueCode::AccountConflict));

        admin
            .query_drop("SET SESSION sql_mode = 'NO_BACKSLASH_ESCAPES'")
            .await
            .unwrap();
        let renamed = Account {
            user: "bee-renamed".into(),
            host: "%".into(),
        };
        let result = execute(
            &mut admin,
            AccountEdit::Save {
                original: Some(user.clone()),
                account: renamed.clone(),
                password: Some(password.into()),
                before: options(false, 12),
                options: options(true, 0),
                grants: vec![
                    grant(None, &["SHOW DATABASES"], &[]),
                    grant(
                        Some("bee_admin_exact"),
                        &["SELECT"],
                        &["GRANT OPTION", "SELECT"],
                    ),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.completed, 4, "{:?}", result.failure);
        assert!(result.journal[1]
            .sql
            .starts_with("ALTER USER 'bee-renamed'@'%' IDENTIFIED WITH"));
        assert!(result.journal[1].sql.contains("BY '[REDACTED]'"));
        let info = detail(&mut admin, &renamed, partial).await.unwrap();
        assert!(info.options.locked);
        assert_eq!(info.plugin, plugin);
        assert!(info.global.is_empty());
        assert_eq!(
            info.schemas["bee_admin_exact"],
            rights(&["GRANT OPTION", "SELECT"])
        );
        assert!(detail(&mut admin, &user, partial).await.is_err());

        let result = execute(
            &mut admin,
            AccountEdit::Save {
                original: Some(renamed.clone()),
                account: renamed.clone(),
                password: None,
                before: options(true, 0),
                options: options(false, 0),
                grants: vec![grant(
                    Some("bee_admin_exact"),
                    &["GRANT OPTION", "SELECT"],
                    &[],
                )],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.completed, 3, "{:?}", result.failure);
        assert!(detail(&mut admin, &renamed, partial)
            .await
            .unwrap()
            .schemas
            .get("bee_admin_exact")
            .is_none());
        let mut client = database::open(
            OptsBuilder::from_opts(opts.clone())
                .db_name(None::<String>)
                .user(Some(renamed.user.clone()))
                .pass(Some(password))
                .into(),
        )
        .await
        .unwrap();
        assert!(client
            .query_drop("SELECT * FROM bee_admin_exact.items")
            .await
            .is_err());

        let result = execute(
            &mut admin,
            AccountEdit::Delete {
                account: renamed.clone(),
            },
        )
        .await
        .unwrap();
        assert_eq!(result.completed, 1, "{:?}", result.failure);
        assert!(result.account.is_none());
        assert!(detail(&mut admin, &renamed, partial).await.is_err());

        admin
            .query_drop("SET GLOBAL partial_revokes = ON")
            .await
            .unwrap();
        let mut partial_admin = database::open(opts.clone()).await.unwrap();
        let result = execute(
            &mut partial_admin,
            AccountEdit::Save {
                original: None,
                account: user.clone(),
                password: Some(password.into()),
                before: options(false, 0),
                options: options(false, 0),
                grants: vec![grant(Some("bee_admin_exact"), &[], &["SELECT"])],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.completed, 2, "{:?}", result.failure);
        let mut client = database::open(
            OptsBuilder::from_opts(opts.clone())
                .db_name(None::<String>)
                .user(Some(user.user.clone()))
                .pass(Some(password))
                .into(),
        )
        .await
        .unwrap();
        client
            .query_drop("SELECT * FROM bee_admin_exact.items")
            .await
            .unwrap();
        assert!(client
            .query_drop("SELECT * FROM beeXadminXexact.items")
            .await
            .is_err());
        execute(
            &mut partial_admin,
            AccountEdit::Delete {
                account: user.clone(),
            },
        )
        .await
        .unwrap();
        partial_admin
            .query_drop("SET GLOBAL partial_revokes = OFF")
            .await
            .unwrap();

        admin
            .query_drop("CREATE USER 'bee-fixture-delegate'@'%' IDENTIFIED BY 'Test-delegate-42!'")
            .await
            .unwrap();
        admin
            .query_drop("GRANT CREATE USER ON *.* TO 'bee-fixture-delegate'@'%'")
            .await
            .unwrap();
        let mut delegate = database::open(
            OptsBuilder::from_opts(opts)
                .db_name(None::<String>)
                .user(Some("bee-fixture-delegate"))
                .pass(Some("Test-delegate-42!"))
                .into(),
        )
        .await
        .unwrap();
        let result = execute(
            &mut delegate,
            AccountEdit::Save {
                original: None,
                account: user.clone(),
                password: Some(password.into()),
                before: options(false, 0),
                options: options(false, 0),
                grants: vec![grant(None, &[], &["SHOW DATABASES"])],
            },
        )
        .await
        .unwrap();
        assert_eq!(result.completed, 1);
        assert_eq!(result.account.as_ref(), Some(&user));
        assert!(result.failure.is_some());
        assert_eq!(result.journal.len(), 2);
        assert!(matches!(result.journal[0].state, StatementState::Complete));
        assert!(matches!(result.journal[1].state, StatementState::Error));
        assert!(detail(&mut admin, &user, false).await.is_ok());
        execute(&mut admin, AccountEdit::Delete { account: user })
            .await
            .unwrap();
        admin
            .query_drop("DROP USER 'bee-fixture-delegate'@'%'")
            .await
            .unwrap();
        admin
            .query_drop("DROP DATABASE bee_admin_exact")
            .await
            .unwrap();
        admin
            .query_drop("DROP DATABASE beeXadminXexact")
            .await
            .unwrap();
    }
}
