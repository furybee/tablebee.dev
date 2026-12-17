use std::time::Instant;

use mysql_async::{prelude::Queryable, Conn};
use serde::{Deserialize, Serialize};

use crate::issue::{Issue, IssueCode};

#[derive(Deserialize, Serialize, PartialEq, Eq)]
pub struct DdlPreview {
    pub sql: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DdlOutcome {
    pub sql: String,
    pub elapsed_ms: u64,
    pub issue: Option<Issue>,
}

impl DdlPreview {
    pub(super) async fn apply_reviewed(
        self,
        reviewed: &Self,
        conn: &mut Conn,
        conflict: IssueCode,
    ) -> Result<DdlOutcome, Issue> {
        if &self != reviewed {
            return Err(conflict.into());
        }
        let started = Instant::now();
        let issue = conn.query_drop(&self.sql).await.err().map(Issue::from);
        Ok(DdlOutcome {
            sql: self.sql,
            elapsed_ms: started.elapsed().as_millis() as u64,
            issue,
        })
    }
}
