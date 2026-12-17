use std::collections::BTreeMap;

use mysql_async::{prelude::Queryable, Params, Value};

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
        let mut query = String::new();
        let mut values = Vec::new();
        let mut offset = 0;
        for (start, end, name) in &self.parameters {
            query.push_str(&sql[offset..*start]);
            query.push('?');
            let value = bindings
                .get(name)
                .ok_or_else(|| Issue::detail(IssueCode::QueryParameter, name))?;
            values.push(
                value
                    .as_ref()
                    .map_or(Value::NULL, |value| Value::from(value.as_str())),
            );
            offset = *end;
        }
        query.push_str(&sql[offset..]);
        Ok((query, Params::Positional(values)))
    }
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
    let mut conn = state.open_active(session).await?;
    tokio::time::timeout(std::time::Duration::from_secs(12), async {
        let parts = inspect(&sql, no_backslash(&mut conn).await?);
        if !parts.readable() || parts.command != "SELECT" {
            return Err(IssueCode::ExplainUnavailable.into());
        }
        let (query, params) = parts.bind(&sql, &parameters)?;
        let plan: Option<String> = conn
            .exec_first(format!("EXPLAIN FORMAT=JSON {query}"), params)
            .await?;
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
