use std::time::Instant;

use mysql_async::{prelude::Queryable, Conn};

use super::{
    directory::open,
    planning::{plan, Statement},
    Account, AccountEdit, AccountOutcome, StatementState, DEADLINE,
};
use crate::{
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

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

pub(super) async fn execute(conn: &mut Conn, edit: AccountEdit) -> Result<AccountOutcome, Issue> {
    let (account, statements) = tokio::time::timeout(DEADLINE, plan(conn, edit))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
    Ok(execute_statements(conn, account, statements).await)
}

pub(super) async fn execute_statements(
    conn: &mut Conn,
    mut account: Option<Account>,
    statements: Vec<Statement>,
) -> AccountOutcome {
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
    AccountOutcome {
        account,
        completed,
        failure,
        journal,
    }
}

pub async fn edit_account(
    state: &Workspace,
    session_id: u64,
    edit: AccountEdit,
) -> Result<AccountOutcome, Issue> {
    use crate::database::DatabaseEngine::*;
    let _operation = state.begin_write(session_id)?;
    match state.engine(session_id)? {
        Postgres => super::postgres::edit(state.open_postgres(session_id).await?, edit).await,
        SingleStore => super::singlestore::edit(&mut open(state, session_id).await?, edit).await,
        Mysql => execute(&mut open(state, session_id).await?, edit).await,
        Sqlite => Err(IssueCode::AccountsUnavailable.into()),
    }
}
