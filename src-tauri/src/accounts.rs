use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::issue::Issue;

mod directory;
mod edits;
mod planning;
mod roles;
pub use roles::{
    access_detail, edit_access, list_access, AccessDetail, AccessEdit, AccessKind, AccessList,
};

pub use directory::{account_detail, account_schemas, list_accounts};
pub use edits::edit_account;

const DEADLINE: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize, JsonSchema)]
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

mod postgres;
mod singlestore;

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
    RolledBack,
    Complete,
    Error,
    Unconfirmed,
}

fn account_list(mut accounts: Vec<Account>, limit: usize, privileges: &[Privilege]) -> AccountList {
    let has_next = accounts.len() > limit;
    accounts.truncate(limit);
    AccountList {
        accounts,
        has_next,
        issue: None,
        privileges: privileges
            .iter()
            .map(|p| PrivilegeInfo {
                name: p.name,
                group: p.group,
                schema: p.schema,
            })
            .collect(),
    }
}

fn validate_grants(
    current: Option<&AccountDetail>,
    grants: &[GrantEdit],
    privileges: &[Privilege],
    schema_rights_are_global: bool,
) -> Result<(), Issue> {
    use crate::issue::IssueCode;
    if grants.len() > 500 {
        return Err(IssueCode::InvalidAccountGrant.into());
    }
    let empty = BTreeSet::new();
    let mut scopes = BTreeSet::new();
    for grant in grants {
        let schema = grant.schema.as_deref();
        if !scopes.insert(schema)
            || grant.before.union(&grant.after).any(|right| {
                !privileges.iter().any(|privilege| {
                    privilege.name == right
                        && (privilege.schema == schema.is_some()
                            || (schema_rights_are_global && schema.is_none()))
                })
            })
        {
            return Err(IssueCode::InvalidAccountGrant.into());
        }
        let existing = current
            .and_then(|detail| match schema {
                None => Some(&detail.global),
                Some(schema) => detail.schemas.get(schema),
            })
            .unwrap_or(&empty);
        if existing != &grant.before {
            return Err(IssueCode::AccountConflict.into());
        }
    }
    Ok(())
}

pub(super) fn validate_password(password: Option<&str>, required: bool) -> Result<(), Issue> {
    if required && password.is_none()
        || password
            .is_some_and(|value| value.is_empty() || value.len() > 4096 || value.contains('\0'))
    {
        return Err(crate::issue::IssueCode::InvalidAccount.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::directory::{detail, partial_revokes};
    use super::edits::execute;
    use super::*;
    use crate::{database, issue::IssueCode};
    use mysql_async::prelude::Queryable;
    use mysql_async::{Opts, OptsBuilder};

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
