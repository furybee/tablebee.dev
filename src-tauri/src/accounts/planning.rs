use std::collections::BTreeSet;
use std::ops::Range;

use mysql_async::{prelude::Queryable, Conn};

use super::directory::{detail, partial_revokes};
use super::{
    Account, AccountEdit, AccountOptions, AccountStatement, GrantEdit, StatementState,
    GRANT_OPTION, PRIVILEGES,
};
use crate::issue::{Issue, IssueCode};

pub(super) struct Statement {
    pub(super) sql: String,
    pub(super) password_literal: Option<Range<usize>>,
    // Only identity changes affect which account the editor reloads.
    pub(super) identity: Option<Option<Account>>,
}

impl Statement {
    pub(super) fn new(sql: String) -> Self {
        Self {
            sql,
            password_literal: None,
            identity: None,
        }
    }

    pub(super) fn with_authentication(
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

    pub(super) fn with_password(mut self, prefix: &str, literal: String) -> Self {
        self.sql.push_str(prefix);
        let start = self.sql.len();
        self.sql.push_str(&literal);
        self.password_literal = Some(start..self.sql.len());
        self
    }

    pub(super) fn into_journal_entry(
        self,
        elapsed_ms: u64,
        state: StatementState,
    ) -> AccountStatement {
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

pub(super) fn valid_account(account: &Account) -> bool {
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

pub(super) fn quote(value: &str, no_backslash: bool) -> String {
    let value = value.replace('\'', "''");
    let value = if no_backslash {
        value
    } else {
        value.replace('\\', "\\\\")
    };
    format!("'{value}'")
}

pub(super) fn account_sql(account: &Account, no_backslash: bool) -> String {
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

pub(super) fn plan_grants(
    statements: &mut Vec<Statement>,
    edit: &GrantEdit,
    to: &str,
    partial: bool,
) {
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

pub(super) async fn plan(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_the_complete_password_literal_in_the_journal_in_both_sql_modes() {
        let password = r"équipe'\u";
        for no_backslash in [true, false] {
            let statement = Statement::new("CREATE USER 'fixture'@'localhost'".to_owned())
                .with_authentication(Some(password), Some("mysql_native_password"), no_backslash);
            assert!(statement.sql.ends_with(&quote(password, no_backslash)));
            let entry = statement.into_journal_entry(5, StatementState::Unconfirmed);
            assert_eq!(
                    entry.sql,
                    "CREATE USER 'fixture'@'localhost' IDENTIFIED WITH `mysql_native_password` BY '[REDACTED]'"
                );
        }
    }

    #[test]
    fn plans_grant_option_changes_and_literal_schema_names() {
        let mut statements = Vec::new();
        let edit = GrantEdit {
            schema: Some("team_a%".into()),
            before: ["SELECT", GRANT_OPTION]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            after: ["INSERT".to_owned()].into_iter().collect(),
        };
        plan_grants(&mut statements, &edit, "'fixture'@'localhost'", false);
        assert_eq!(
            statements
                .iter()
                .map(|statement| statement.sql.as_str())
                .collect::<Vec<_>>(),
            [
                "REVOKE GRANT OPTION ON `team\\_a\\%`.* FROM 'fixture'@'localhost'",
                "REVOKE SELECT ON `team\\_a\\%`.* FROM 'fixture'@'localhost'",
                "GRANT INSERT ON `team\\_a\\%`.* TO 'fixture'@'localhost'",
            ]
        );
        assert_eq!(schema_sql("team_a%", true), "`team_a%`.*");
    }
}
