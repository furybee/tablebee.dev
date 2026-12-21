use std::collections::BTreeMap;

use mysql_async::{prelude::Queryable, Params, Value};
use rusqlite::fallible_iterator::FallibleIterator;

use crate::issue::{Issue, IssueCode};
use crate::workspace::Workspace;

pub type Bindings = BTreeMap<String, Option<String>>;

pub struct SqlParts {
    pub command: String,
    parameters: Vec<(usize, usize, String)>,
    safe: bool,
}

pub fn inspect(sql: &str, no_backslash: bool) -> SqlParts {
    let bytes = sql.as_bytes();
    let mut index = 0;
    let mut depth = 0usize;
    let mut root = Vec::new();
    let mut parameters = Vec::new();
    let mut safe = true;
    let mut ended = false;
    while let Some(&byte) = bytes.get(index) {
        let next = bytes.get(index + 1).copied();
        match byte {
            byte if byte.is_ascii_whitespace() => index += 1,
            b'#' | b'-'
                if byte == b'#'
                    || (next == Some(b'-')
                        && bytes.get(index + 2).is_none_or(u8::is_ascii_whitespace)) =>
            {
                index = bytes[index..]
                    .iter()
                    .position(|byte| matches!(byte, b'\n' | b'\r'))
                    .map_or(bytes.len(), |offset| index + offset + 1);
            }
            b'/' if next == Some(b'*') => {
                if bytes.get(index + 2) == Some(&b'!')
                    || (bytes
                        .get(index + 2)
                        .is_some_and(|byte| byte.eq_ignore_ascii_case(&b'M'))
                        && bytes.get(index + 3) == Some(&b'!'))
                {
                    safe = false;
                }
                let Some(end) = sql[index + 2..].find("*/") else {
                    safe = false;
                    break;
                };
                index += end + 4;
            }
            _ => {
                if ended {
                    safe = false;
                }
                match byte {
                    b';' => {
                        ended = true;
                        index += 1;
                    }
                    b'(' => {
                        depth += 1;
                        index += 1;
                    }
                    b')' => {
                        depth = depth.saturating_sub(1);
                        index += 1;
                    }
                    b'\'' | b'"' | b'`' => {
                        index += 1;
                        let mut closed = false;
                        while let Some(&current) = bytes.get(index) {
                            index += 1;
                            if current == b'\\' && byte != b'`' && !no_backslash {
                                index += 1;
                            } else if current == byte {
                                if bytes.get(index) == Some(&byte) {
                                    index += 1;
                                } else {
                                    closed = true;
                                    break;
                                }
                            }
                        }
                        safe &= closed;
                    }
                    b':' if next == Some(b'=') => {
                        safe = false;
                        index += 2;
                    }
                    b':' if next.is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_') => {
                        let start = index;
                        index += 2;
                        while bytes
                            .get(index)
                            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                        {
                            index += 1;
                        }
                        parameters.push((start, index, sql[start + 1..index].to_owned()));
                    }
                    byte if byte.is_ascii_alphabetic() || byte == b'_' => {
                        let start = index;
                        index += 1;
                        while bytes
                            .get(index)
                            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                        {
                            index += 1;
                        }
                        let word = sql[start..index].to_ascii_uppercase();
                        if matches!(
                            word.as_str(),
                            "INTO"
                                | "GET_LOCK"
                                | "RELEASE_LOCK"
                                | "RELEASE_ALL_LOCKS"
                                | "UPDATE"
                                | "LOCK"
                                | "ANALYZE"
                        ) {
                            safe = false;
                        }
                        if depth == 0 {
                            root.push(word);
                        }
                    }
                    _ => index += 1,
                }
            }
        }
    }
    let initial = root.first().map_or("", String::as_str);
    let command = if initial == "WITH" {
        root.iter()
            .skip(1)
            .map(String::as_str)
            .find(|word| matches!(*word, "SELECT" | "UPDATE" | "DELETE" | "INSERT" | "REPLACE"))
            .unwrap_or("")
    } else {
        initial
    };
    // Parenthesized SELECTs are supported when MySQL accepts them, through
    // normal writable sessions. Read-only and export operations are narrower.
    safe &= depth == 0 && matches!(command, "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN");
    SqlParts {
        command: command.to_owned(),
        parameters,
        safe,
    }
}

impl SqlParts {
    pub fn readable(&self) -> bool {
        self.safe
    }

    pub fn bind(&self, sql: &str, bindings: &Bindings) -> Result<(String, Params), Issue> {
        let mut values = Vec::new();
        let query = self.replace_parameters(sql, bindings, |query, value| {
            query.push('?');
            values.push(value);
        })?;
        Ok((query, Params::Positional(values)))
    }

    fn replace_parameters(
        &self,
        sql: &str,
        bindings: &Bindings,
        mut replace: impl FnMut(&mut String, Value),
    ) -> Result<String, Issue> {
        let mut query = String::new();
        let mut offset = 0;
        for (start, end, name) in &self.parameters {
            query.push_str(&sql[offset..*start]);
            let value = bindings
                .get(name)
                .ok_or_else(|| Issue::detail(IssueCode::QueryParameter, name))?;
            replace(
                &mut query,
                value
                    .as_ref()
                    .map_or(Value::NULL, |value| Value::from(value.as_str())),
            );
            offset = *end;
        }
        query.push_str(&sql[offset..]);
        Ok(query)
    }
}

pub fn check_mcp_read(sql: &str, engine: crate::database::DatabaseEngine) -> Result<(), Issue> {
    use crate::database::DatabaseEngine;
    let no_backslash = matches!(engine, DatabaseEngine::Postgres | DatabaseEngine::Sqlite);
    let parts = inspect(sql, no_backslash);
    if !parts.readable() {
        return Err(IssueCode::ReadOnlyConnection.into());
    }
    Ok(())
}

pub fn bind_text(sql: &str, parameters: &Bindings, no_backslash: bool) -> Result<String, Issue> {
    inspect(sql, no_backslash).replace_parameters(sql, parameters, |query, value| {
        query.push_str(&value.as_sql(no_backslash));
    })
}

pub async fn no_backslash(conn: &mut mysql_async::Conn) -> Result<bool, Issue> {
    let mode: Option<String> = conn.query_first("SELECT @@SESSION.sql_mode").await?;
    Ok(mode
        .as_deref()
        .is_some_and(|mode| mode.split(',').any(|value| value == "NO_BACKSLASH_ESCAPES")))
}

pub async fn explain(
    state: &Workspace,
    session: u64,
    sql: String,
    parameters: Bindings,
) -> Result<serde_json::Value, Issue> {
    let _operation = state.begin_read(session)?;
    let engine = state.engine(session)?;
    if sql.len() > 1024 * 1024 {
        return Err(IssueCode::SqlTooLong.into());
    }
    if engine == crate::database::DatabaseEngine::Sqlite {
        return state
            .sqlite_options(session)?
            .read(move |conn| {
                let query = format!("EXPLAIN QUERY PLAN {sql}");
                let mut batch = rusqlite::Batch::new(conn, &query);
                let mut statement = batch.next()?.ok_or(IssueCode::ExplainUnavailable)?;
                if statement.column_count() != 4 || batch.next()?.is_some() {
                    return Err(IssueCode::ExplainUnavailable.into());
                }
                crate::database::sqlite::bind(&mut statement, &parameters)?;
                let mut rows = statement.raw_query();
                let mut steps = Vec::new();
                while let Some(row) = rows.next()? {
                    if steps.len() >= 2000 {
                        return Err(IssueCode::ExplainUnavailable.into());
                    }
                    steps.push(serde_json::json!({
                        "id": row.get::<_, i64>(0)?, "parent": row.get::<_, i64>(1)?,
                        "detail": row.get::<_, String>(3)?,
                    }));
                }
                Ok(serde_json::json!({ "engine": "sqlite", "steps": steps }))
            })
            .await;
    }
    if engine == crate::database::DatabaseEngine::Postgres {
        if !parameters.is_empty() {
            return Err(IssueCode::PostgresParameters.into());
        }
        let conn = state.open_postgres(session).await?;
        let row = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            conn.client
                .query_one(&format!("EXPLAIN (FORMAT JSON) {sql}"), &[]),
        )
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
        return row.try_get(0).map_err(Issue::from);
    }
    let mut conn = state.open_active(session).await?;
    tokio::time::timeout(std::time::Duration::from_secs(12), async {
        let no_backslash = no_backslash(&mut conn).await?;
        let parts = inspect(&sql, no_backslash);
        if !parts.readable() || parts.command != "SELECT" {
            return Err(IssueCode::ExplainUnavailable.into());
        }
        let plan: Option<String> = match engine {
            crate::database::DatabaseEngine::Mysql => {
                let (query, params) = parts.bind(&sql, &parameters)?;
                conn.exec_first(format!("EXPLAIN FORMAT=JSON {query}"), params)
                    .await?
            }
            crate::database::DatabaseEngine::SingleStore => {
                // SingleStore accepts EXPLAIN JSON through the text protocol.
                let query = bind_text(&sql, &parameters, no_backslash)?;
                conn.query_first(format!("EXPLAIN JSON {query}")).await?
            }
            crate::database::DatabaseEngine::Postgres | crate::database::DatabaseEngine::Sqlite => {
                unreachable!()
            }
        };
        serde_json::from_str(&plan.ok_or(IssueCode::ExplainUnavailable)?)
            .map_err(|error| Issue::detail(IssueCode::ExplainUnavailable, error))
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_protocol_parameters_inside_literals_in_both_sql_modes() {
        let sql = "SELECT :path, ':path', :empty";
        let bindings = Bindings::from([
            ("path".into(), Some("O'Reilly\\docs".into())),
            ("empty".into(), None),
        ]);
        for (no_backslash, expected) in [
            (false, r"SELECT 'O\'Reilly\\docs', ':path', NULL"),
            (true, r"SELECT 'O''Reilly\docs', ':path', NULL"),
        ] {
            let result = inspect(sql, no_backslash)
                .replace_parameters(sql, &bindings, |query, value| {
                    query.push_str(&value.as_sql(no_backslash));
                })
                .unwrap();
            assert_eq!(result, expected);
            assert!(inspect(&result, no_backslash).readable());
        }
    }

    #[test]
    fn checks_statement_boundaries_and_binds_unquoted_parameters() {
        let read = inspect(
            "WITH c AS (SELECT :id) SELECT ':id', :id, :empty FROM c; -- done",
            false,
        );
        assert!(read.readable());
        assert_eq!(read.command, "SELECT");
        let (sql, args) = read
            .bind(
                "WITH c AS (SELECT :id) SELECT ':id', :id, :empty FROM c; -- done",
                &BTreeMap::from([
                    ("id".to_string(), Some("a'\\b".to_string())),
                    ("empty".to_string(), None),
                ]),
            )
            .unwrap();
        assert_eq!(
            sql,
            "WITH c AS (SELECT ?) SELECT ':id', ?, ? FROM c; -- done"
        );
        assert_eq!(
            args,
            Params::Positional(vec![
                Value::from("a'\\b"),
                Value::from("a'\\b"),
                Value::NULL
            ])
        );
        for sql in [
            "SELECT 1; DELETE FROM t",
            "WITH c AS (SELECT 1) DELETE FROM t",
            "SELECT 1 INTO OUTFILE 'x'",
            "SELECT GET_LOCK('x', 1)",
            "SELECT 1 /*!50000 INTO OUTFILE 'x' */",
            "EXPLAIN ANALYZE SELECT 1",
        ] {
            assert!(!inspect(sql, false).readable(), "{sql}");
        }
    }
}
