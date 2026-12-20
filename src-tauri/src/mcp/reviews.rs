use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::tools::{result, ConnectionEvent, ReviewId};
use super::{key, Service};
use crate::{
    accounts::{self, AccessEdit, AccessKind, AccountEdit},
    catalog::{
        self, DdlOutcome, DdlPreview, IndexEdit, NewDatabase, SchemaEdit, StagedChange,
        TableAction, TableRef,
    },
    database::ConnectionInfo,
    issue::{Issue, IssueCode},
    query_tools::Bindings,
    workspace,
};

const REVIEW_LIFETIME: Duration = Duration::from_secs(600);

pub(super) struct Review {
    id: String,
    target: ConnectionInfo,
    expires: Instant,
    operation: Operation,
}

pub(super) enum Operation {
    Query {
        sql: String,
        parameters: Option<Bindings>,
    },
    Changes(Vec<StagedChange>),
    Account(Box<AccountEdit>),
    Access(AccessKind, Box<AccessEdit>),
    CreateDatabase {
        database: NewDatabase,
        sql: String,
    },
    Index {
        table: TableRef,
        edit: IndexEdit,
        preview: DdlPreview,
    },
    Table {
        table: TableRef,
        edit: TableAction,
        preview: DdlPreview,
    },
    Schema {
        table: TableRef,
        edit: SchemaEdit,
        preview: DdlPreview,
    },
}

impl Service {
    fn journal_ddl(&self, session: u64, outcome: &DdlOutcome) {
        self.journal(
            session,
            "schemaWrite",
            json!([{
                "sql": outcome.sql, "elapsedMs": outcome.elapsed_ms,
                "state": if outcome.issue.is_some() { "error" } else { "complete" }
            }]),
        );
    }

    pub(super) fn prepare(
        &self,
        session: &str,
        target: ConnectionInfo,
        operation: Operation,
        preview: Value,
    ) -> Result<Value, Issue> {
        let id = key();
        let reply = json!({ "reviewId": id, "connection": target, "preview": preview });
        let mut sessions = self.sessions.lock().unwrap();
        let entry = sessions.get_mut(session).ok_or(IssueCode::McpReview)?;
        entry.review = Some(Review {
            id,
            target,
            expires: Instant::now() + REVIEW_LIFETIME,
            operation,
        });
        Ok(reply)
    }

    fn track_query(self: &Arc<Self>, session: u64, query_id: u64) {
        self.emit(
            "tablebee:mcp-query",
            json!({ "sessionId": session, "id": query_id, "running": true }),
        );
        let service = self.clone();
        tokio::spawn(async move {
            let finished = loop {
                match workspace::query_status(&service.workspace, query_id, 0) {
                    Ok(Some(status)) if status.running() => {
                        tokio::time::sleep(Duration::from_millis(125)).await
                    }
                    Ok(Some(status)) => break serde_json::to_value(status).ok(),
                    _ => break None,
                }
            };
            service.emit(
                "tablebee:mcp-query",
                json!({ "sessionId": session, "id": query_id, "running": false }),
            );
            if let Some(status) = finished {
                service.journal(
                    session,
                    "sqlQuery",
                    json!([{
                        "sql": format!("/* MCP SQL #{} */", query_id),
                        "elapsedMs": status["elapsedMs"], "state": status["state"],
                    }]),
                );
                if let Ok(target) = workspace::query_target(&service.workspace).await {
                    if target.session_id == session {
                        service.emit(
                            "tablebee:mcp-connection",
                            ConnectionEvent::Database {
                                session_id: session,
                                schema: target.namespace().into(),
                            },
                        );
                    }
                }
            }
        });
    }

    pub(super) async fn apply_review(
        self: &Arc<Self>,
        session: &str,
        input: ReviewId,
    ) -> Result<Value, Issue> {
        let review = {
            let mut sessions = self.sessions.lock().unwrap();
            let entry = sessions.get_mut(session).ok_or(IssueCode::McpReview)?;
            if !entry.review.as_ref().is_some_and(|review| {
                review.id == input.review_id && Instant::now() < review.expires
            }) {
                return Err(IssueCode::McpReview.into());
            }
            entry.review.take().ok_or(IssueCode::McpReview)?
        };
        let id = review.target.session_id;
        let current = self.workspace.current_connection()?;
        if current.session_id != id {
            return Err(IssueCode::McpTargetChanged.into());
        }
        match review.operation {
            Operation::Query { sql, parameters } => {
                let current = workspace::query_target(&self.workspace).await?;
                if current.session_id != id || current.namespace() != review.target.namespace() {
                    return Err(IssueCode::McpTargetChanged.into());
                }
                let query_id = workspace::start_query_with_bindings(
                    &self.workspace,
                    sql,
                    None,
                    Some(&current),
                    parameters,
                )?;
                self.track_query(id, query_id);
                Ok(json!({ "id": query_id }))
            }
            Operation::Changes(changes) => {
                let applied = catalog::apply_table_changes(&self.workspace, id, changes).await?;
                let statements: Vec<_> = applied.statements.iter().map(|sql|
                    json!({ "sql": sql, "elapsedMs": applied.elapsed_ms, "state": "complete" })).collect();
                self.journal(id, "tableWrite", result(statements)?);
                self.emit("tablebee:mcp-data", json!({ "sessionId": id }));
                result(applied)
            }
            Operation::Account(edit) => {
                let outcome = accounts::edit_account(&self.workspace, id, *edit).await?;
                self.journal(id, "accountWrite", result(&outcome.journal)?);
                result(outcome)
            }
            Operation::Access(kind, edit) => {
                let outcome = accounts::edit_access(&self.workspace, id, kind, *edit).await?;
                self.journal(id, "accountWrite", result(&outcome.journal)?);
                result(outcome)
            }
            Operation::CreateDatabase { database, sql } => {
                let outcome =
                    catalog::create_database(&self.workspace, id, database, Some(&sql)).await?;
                self.journal_ddl(id, &outcome);
                if outcome.issue.is_none() {
                    self.emit(
                        "tablebee:mcp-connection",
                        ConnectionEvent::Catalog { session_id: id },
                    );
                }
                result(outcome)
            }
            Operation::Table {
                table,
                edit,
                preview,
            } => {
                let outcome = catalog::apply_table_action(
                    &self.workspace,
                    id,
                    table.clone(),
                    &edit,
                    &preview,
                )
                .await?;
                self.journal_ddl(id, &outcome);
                if outcome.issue.is_none() {
                    self.emit("tablebee:mcp-data", json!({
                        "sessionId": id, "table": table, "structure": !matches!(edit, TableAction::Truncate),
                        "dropped": matches!(edit, TableAction::Drop),
                    }));
                }
                result(outcome)
            }
            Operation::Schema {
                table,
                edit,
                preview,
            } => {
                let outcome =
                    catalog::apply_schema(&self.workspace, id, table.clone(), &edit, &preview)
                        .await?;
                self.journal_ddl(id, &outcome);
                if outcome.issue.is_none() {
                    self.emit(
                        "tablebee:mcp-data",
                        json!({ "sessionId": id, "table": table, "structure": true }),
                    );
                }
                result(outcome)
            }
            Operation::Index {
                table,
                edit,
                preview,
            } => {
                let outcome =
                    catalog::apply_index(&self.workspace, id, table.clone(), &edit, &preview)
                        .await?;
                self.journal_ddl(id, &outcome);
                if outcome.issue.is_none() {
                    self.emit(
                        "tablebee:mcp-data",
                        json!({ "sessionId": id, "table": table }),
                    );
                }
                result(outcome)
            }
        }
    }
}
