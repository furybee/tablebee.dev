use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use mysql_async::{
    prelude::{Protocol, Queryable},
    Conn, QueryResult, Row,
};
use rusqlite::fallible_iterator::FallibleIterator;

use super::{
    connections::mysql_namespace,
    queries::{QueryRun, ResultSet, RunState},
    Backend, Session,
};
use crate::{
    database::{self, sqlite, ColumnInfo},
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    results::{ResultWriter, MAX_COLUMNS, MAX_RESULT_SETS},
};

const PUBLISH_INTERVAL: Duration = Duration::from_millis(125);

struct Output<'a> {
    run: &'a QueryRun,
    writer: ResultWriter,
    current: Option<(usize, u64)>,
    clipped: bool,
}

enum QueryError {
    Driver(mysql_async::Error),
    Storage(io::Error),
    Limit(IssueCode),
    Connection(Issue),
}

impl From<mysql_async::Error> for QueryError {
    fn from(error: mysql_async::Error) -> Self {
        Self::Driver(error)
    }
}

impl From<rusqlite::Error> for QueryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Connection(error.into())
    }
}

impl From<io::Error> for QueryError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

pub(super) async fn execute(
    run: &Arc<QueryRun>,
    session: &Session,
    sql: String,
    writer: ResultWriter,
    parameters: Option<Bindings>,
    refresh_namespace: bool,
) {
    if let Backend::Sqlite { connection, .. } = &session.backend {
        let conn = Arc::clone(connection).lock_owned().await;
        let worker_run = Arc::clone(run);
        let read_only = session.info.read_only;
        let outcome = sqlite::interruptible(&run.cancel, conn, move |conn, cancelled| {
            let mut output = Output {
                run: &worker_run,
                writer,
                current: None,
                clipped: false,
            };
            let parameters = parameters.unwrap_or_default();
            let result =
                consume_sqlite_results(conn, &sql, &parameters, read_only, cancelled, &mut output);
            finish_outcome(&mut output, Some(result))
        })
        .await;
        let (state, message) = match outcome {
            Ok(Some((state, message, _))) => (state, message),
            Ok(None) => (RunState::Cancelled, Some(IssueCode::Cancelled.into())),
            Err(error) => (RunState::Error, Some(error)),
        };
        run.update(|status| {
            status.state = state;
            status.message = message;
        });
        return;
    }
    let mut output = Output {
        run,
        writer,
        current: None,
        clipped: false,
    };
    let Backend::Mysql {
        options,
        connection,
    } = &session.backend
    else {
        execute_postgres(session, sql, output, parameters, refresh_namespace).await;
        return;
    };
    let mut session_conn = connection.lock().await;
    let mut running_id = None;
    let outcome = tokio::select! {
        biased;
        _ = run.cancel.notified() => None,
        result = async {
            if session_conn.is_none() {
                *session_conn = Some(session.open_mysql(options).await.map_err(QueryError::Connection)?);
            }
            let conn = session_conn.as_mut().expect("session connection is initialized");
            running_id = Some(conn.id());
            read_results(
                conn, &sql, &mut output, session.info.read_only,
                session.info.engine == database::DatabaseEngine::SingleStore, parameters.as_ref(),
            ).await
        } => Some(result),
    };

    let (state, message, abort) = finish_outcome(&mut output, outcome);
    let mut session_reset = false;
    let mut warning = None;
    if abort {
        if let Some(id) = running_id {
            if let Err(error) = database::kill(options.clone(), id).await {
                warning = Some(Issue::detail(IssueCode::CancelUnconfirmed, error));
            }
            session_conn.take();
            session_reset = true;
        }
    } else if session_conn.as_ref().is_some_and(Conn::is_disconnected) {
        session_conn.take();
        session_reset = true;
    }
    // Keep connection metadata in sync before clients see a terminal state.
    if refresh_namespace && !abort {
        if let Some(conn) = session_conn.as_mut() {
            if let Ok(namespace) = mysql_namespace(conn).await {
                *session.namespace.lock().unwrap() = namespace;
            }
        }
    }
    drop(session_conn);
    run.update(|status| {
        status.state = state;
        status.message = message;
        status.warning = warning;
        status.session_reset = session_reset;
    });
}

fn finish_outcome(
    output: &mut Output<'_>,
    outcome: Option<Result<(), QueryError>>,
) -> (RunState, Option<Issue>, bool) {
    let (state, message, abort) = match outcome {
        Some(Ok(())) => (RunState::Complete, None, false),
        Some(Err(QueryError::Connection(error))) => (RunState::Error, Some(error), false),
        Some(Err(QueryError::Driver(error))) => (RunState::Error, Some(error.into()), false),
        Some(Err(QueryError::Storage(error))) => (RunState::Error, Some(error.into()), true),
        Some(Err(QueryError::Limit(reason))) => (RunState::Limited, Some(reason.into()), true),
        None => (RunState::Cancelled, Some(IssueCode::Cancelled.into()), true),
    };
    match output.publish() {
        Ok(()) => (state, message, abort),
        Err(error) => (RunState::Error, Some(error.into()), abort),
    }
}

async fn execute_postgres(
    session: &Session,
    sql: String,
    mut output: Output<'_>,
    parameters: Option<Bindings>,
    refresh_namespace: bool,
) {
    let Backend::Postgres {
        options,
        connection,
    } = &session.backend
    else {
        unreachable!()
    };
    let run = output.run;
    let mut connection = connection.lock().await;
    let mut cancel = None;
    let outcome = tokio::select! {
        biased;
        _ = run.cancel.notified() => None,
        result = async {
            if parameters.is_some_and(|parameters| !parameters.is_empty()) {
                return Err(QueryError::Connection(IssueCode::PostgresParameters.into()));
            }
            if connection.as_ref().is_none_or(|conn| conn.client.is_closed()) {
                *connection = Some(session.open_postgres(options).await.map_err(QueryError::Connection)?);
            }
            let client = &connection.as_ref().unwrap().client;
            cancel = Some(client.cancel_token());
            if session.info.read_only {
                query_tools::check_mcp_read(&sql, database::DatabaseEngine::Postgres).map_err(QueryError::Connection)?;
                // The extended protocol rejects scripts. In a read-only transaction PostgreSQL
                // also checks writes hidden in queries and database functions.
                client.batch_execute("BEGIN READ ONLY").await.map_err(|error| QueryError::Connection(error.into()))?;
                let outcome = async {
                    client.prepare(&sql).await.map_err(|error| QueryError::Connection(error.into()))?;
                    consume_postgres_results(client, &sql, &mut output).await
                }.await;
                client.batch_execute("ROLLBACK").await.map_err(|error| QueryError::Connection(error.into()))?;
                outcome
            } else {
                consume_postgres_results(client, &sql, &mut output).await
            }
        } => Some(result),
    };
    let (state, message, abort) = finish_outcome(&mut output, outcome);
    let abort_session = abort && cancel.is_some();
    let warning = if abort {
        if let Some(token) = cancel {
            options
                .cancel(token)
                .await
                .err()
                .map(|error| Issue::detail(IssueCode::CancelUnconfirmed, error))
        } else {
            None
        }
    } else {
        None
    };
    let reset = abort_session
        || connection
            .as_ref()
            .is_some_and(|conn| conn.client.is_closed());
    if reset {
        connection.take();
    }
    if refresh_namespace && !abort {
        if let Some(conn) = connection.as_ref() {
            if let Ok(namespace) = database::postgres::current_schema(&conn.client).await {
                *session.namespace.lock().unwrap() = namespace;
            }
        }
    }
    drop(connection);
    run.update(|status| {
        status.state = state;
        status.message = message;
        status.warning = warning;
        status.session_reset = reset;
    });
}

async fn consume_postgres_results(
    client: &tokio_postgres::Client,
    sql: &str,
    output: &mut Output<'_>,
) -> Result<(), QueryError> {
    use tokio_postgres::SimpleQueryMessage;
    let stream = client
        .simple_query_raw(sql)
        .await
        .map_err(|error| QueryError::Connection(error.into()))?;
    tokio::pin!(stream);
    let mut tick = tokio::time::interval(PUBLISH_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut has_columns = false;
    loop {
        let message = tokio::select! {
            biased;
            _ = tick.tick() => { output.publish()?; continue; }
            item = stream.next() => item,
        };
        let Some(message) = message else {
            return Ok(());
        };
        match message.map_err(|error| QueryError::Connection(error.into()))? {
            SimpleQueryMessage::RowDescription(columns) => {
                if columns.len() > MAX_COLUMNS {
                    return Err(QueryError::Limit(IssueCode::ColumnLimit));
                }
                output.start_set(
                    columns
                        .iter()
                        .map(|column| ColumnInfo {
                            name: column.name().into(),
                            kind: "TEXT".into(),
                        })
                        .collect(),
                    None,
                )?;
                has_columns = true;
            }
            SimpleQueryMessage::Row(row) => {
                let (cells, clipped) =
                    database::postgres::preview_row((0..row.len()).map(|index| row.get(index)));
                output.row(&cells, clipped)?;
            }
            SimpleQueryMessage::CommandComplete(count) => {
                if !has_columns {
                    output.start_set(Vec::new(), Some(count.to_string()))?;
                }
                output.publish()?;
                has_columns = false;
            }
            _ => {}
        }
    }
}

fn consume_sqlite_results(
    conn: &rusqlite::Connection,
    sql: &str,
    parameters: &Bindings,
    read_only: bool,
    cancelled: &AtomicBool,
    output: &mut Output<'_>,
) -> Result<(), QueryError> {
    let mut batch = rusqlite::Batch::new(conn, sql);
    let mut last_publish = Instant::now();
    for index in 0..=MAX_RESULT_SETS {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(mut statement) = batch.next()? else {
            return Ok(());
        };
        if index == MAX_RESULT_SETS {
            return Err(QueryError::Limit(IssueCode::SetLimit));
        }
        if read_only && !statement.readonly() {
            return Err(QueryError::Connection(IssueCode::ReadOnlyConnection.into()));
        }
        sqlite::bind(&mut statement, parameters).map_err(QueryError::Connection)?;
        let count = statement.column_count();
        if count > MAX_COLUMNS {
            return Err(QueryError::Limit(IssueCode::ColumnLimit));
        }
        if count == 0 {
            let changes = conn.total_changes();
            statement.raw_execute()?;
            output.start_set(
                Vec::new(),
                Some((conn.total_changes() - changes).to_string()),
            )?;
            continue;
        }
        output.start_set(sqlite::columns(&statement), None)?;
        let mut rows = statement.raw_query();
        while !cancelled.load(Ordering::Relaxed) {
            let Some(row) = rows.next()? else { break };
            let (values, clipped) = sqlite::preview_row(row, count)?;
            output.row(&values, clipped)?;
            if last_publish.elapsed() >= PUBLISH_INTERVAL {
                output.publish()?;
                last_publish = Instant::now();
            }
        }
        output.publish()?;
    }
    Ok(())
}

async fn read_results(
    conn: &mut Conn,
    sql: &str,
    output: &mut Output<'_>,
    read_only: bool,
    singlestore: bool,
    parameters: Option<&Bindings>,
) -> Result<(), QueryError> {
    if read_only || parameters.is_some() {
        let parts = query_tools::inspect(
            sql,
            query_tools::no_backslash(conn)
                .await
                .map_err(QueryError::Connection)?,
        );
        if read_only && !parts.readable() {
            return Err(QueryError::Connection(IssueCode::ReadOnlyConnection.into()));
        }
        let empty = Bindings::new();
        let (query, params) = parts
            .bind(sql, parameters.unwrap_or(&empty))
            .map_err(QueryError::Connection)?;
        // SingleStore does not support a read-only transaction. Send a single
        // checked statement through the prepared protocol and rely on SQL grants
        // to limit the account's data and routine access.
        let protected_transaction = read_only && !singlestore;
        if protected_transaction {
            conn.query_drop("START TRANSACTION READ ONLY").await?;
        }
        let outcome = async {
            let result = conn.exec_iter(query, params).await?;
            consume_results(result, output).await
        }
        .await;
        if protected_transaction {
            conn.query_drop("ROLLBACK").await?;
        }
        outcome
    } else {
        consume_results(conn.query_iter(sql).await?, output).await
    }
}

async fn consume_results<P: Protocol + Unpin>(
    mut result: QueryResult<'_, '_, P>,
    output: &mut Output<'_>,
) -> Result<(), QueryError> {
    let mut tick = tokio::time::interval(PUBLISH_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    while let Some(mut stream) = result.stream::<Row>().await? {
        let columns = stream.columns();
        if columns.len() > MAX_COLUMNS {
            return Err(QueryError::Limit(IssueCode::ColumnLimit));
        }
        let affected = columns
            .is_empty()
            .then(|| stream.affected_rows().to_string());
        output.start_set(
            columns.iter().map(database::column_info).collect(),
            affected,
        )?;
        loop {
            let item = tokio::select! {
                biased;
                _ = tick.tick() => {
                    output.publish()?;
                    continue;
                }
                item = stream.next() => item,
            };
            let Some(row) = item else { break };
            let (values, clipped) = database::preview_row(row?, &columns);
            output.row(&values, clipped)?;
        }
        output.publish()?;
    }
    Ok(())
}

impl Output<'_> {
    fn start_set(
        &mut self,
        columns: Vec<ColumnInfo>,
        affected_rows: Option<String>,
    ) -> Result<(), QueryError> {
        let index = self.run.status.lock().unwrap().sets.len();
        if index >= MAX_RESULT_SETS {
            return Err(QueryError::Limit(IssueCode::SetLimit));
        }
        let first = self.writer.rows_written();
        self.clipped = false;
        self.current = Some((index, first));
        self.run.update(|status| {
            status.sets.push(ResultSet {
                first_row: first,
                columns,
                row_count: 0,
                affected_rows,
                clipped: false,
            })
        });
        Ok(())
    }

    fn row(&mut self, values: &[Option<String>], clipped: bool) -> Result<(), QueryError> {
        if !self.writer.append(&values)? {
            return Err(QueryError::Limit(IssueCode::CacheLimit));
        }
        self.clipped |= clipped;
        if self
            .current
            .is_some_and(|(_, first)| self.writer.rows_written() == first + 1)
        {
            self.publish()?;
        }
        Ok(())
    }

    fn publish(&mut self) -> io::Result<()> {
        let Some((index, first)) = self.current else {
            return Ok(());
        };
        let row_count = self.writer.rows_written() - first;
        if self.run.status.lock().unwrap().sets[index].row_count == row_count {
            return Ok(());
        }
        self.writer.flush()?;
        self.run.update(|status| {
            let result = &mut status.sets[index];
            result.row_count = row_count;
            result.clipped = self.clipped;
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        database::ConnectionInfo,
        results::{ResultFiles, PAGE_ROWS},
    };
    use mysql_async::Opts;
    use std::sync::Mutex;
    use std::time::Instant;
    use tokio::sync::Mutex as AsyncMutex;

    #[tokio::test]
    #[ignore = "requires a disposable MySQL server; see README"]
    async fn streams_mysql_results_and_cancels_the_session() {
        let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
        let connection = database::open(options.clone()).await.unwrap();
        let session = Session {
            info: ConnectionInfo {
                engine: database::DatabaseEngine::Mysql,
                session_id: 1,
                name: String::new(),
                host: String::new(),
                port: 0,
                user: String::new(),
                database: String::new(),
                schema: None,
                tls: false,
                tls_ca: None,
                version: String::new(),
                environment: database::Environment::Local,
                read_only: false,
                ssh: None,
            },
            backend: Backend::Mysql {
                options,
                connection: AsyncMutex::new(Some(connection)),
            },
            _tunnel: None,
            namespace: Mutex::new(String::new()),
        };
        let names = database::list_columns(
            session.mysql_options().unwrap().clone(),
            "information_schema".into(),
            "SCHEMATA".into(),
        )
        .await
        .unwrap();
        assert!(names.iter().any(|name| name == "SCHEMA_NAME"));

        let (run, writer) = run_pair();
        let sql = "CREATE TEMPORARY TABLE tablebee_stream_test (n BIGINT UNSIGNED);
                   INSERT INTO tablebee_stream_test VALUES (18446744073709551615);
                   SELECT n AS duplicate, NULL AS duplicate FROM tablebee_stream_test;
                   SELECT n FROM tablebee_stream_test WHERE FALSE;";
        execute(&run, &session, sql.into(), writer, None, false).await;
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Complete, "{:?}", status.message);
            assert_eq!(status.sets.len(), 4);
            assert_eq!(status.sets[1].affected_rows.as_deref(), Some("1"));
            assert_eq!(
                status.sets[2].columns[0].name,
                status.sets[2].columns[1].name
            );
            assert_eq!(status.sets[3].columns.len(), 1);
            assert_eq!(status.sets[3].row_count, 0);
        }
        let row: serde_json::Value =
            serde_json::from_slice(&run.files.page(0, 1).unwrap()).unwrap();
        assert_eq!(row, serde_json::json!([["18446744073709551615", null]]));

        let (run, writer) = run_pair();
        let million_rows = "WITH digits AS (
            SELECT 0 AS n UNION ALL SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3
            UNION ALL SELECT 4 UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7
            UNION ALL SELECT 8 UNION ALL SELECT 9)
            SELECT a.n, 'tablebee' AS label
            FROM digits a, digits b, digits c, digits d, digits e, digits f";
        let started = Instant::now();
        let (_, readable_while_running) = tokio::join!(
            execute(&run, &session, million_rows.into(), writer, None, false),
            async {
                loop {
                    let (state, rows) = {
                        let status = run.status.lock().unwrap();
                        (
                            status.state,
                            status.sets.first().map_or(0, |set| set.row_count),
                        )
                    };
                    if state != RunState::Running {
                        break false;
                    }
                    if rows > 0 {
                        let first = run.files.page(0, 1).unwrap();
                        assert!(serde_json::from_slice::<Vec<[String; 2]>>(&first).is_ok());
                        break true;
                    }
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            },
        );
        assert!(readable_while_running);
        println!("MySQL stream, 1,000,000 rows: {:?}", started.elapsed());
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Complete, "{:?}", status.message);
            assert_eq!(status.sets[0].row_count, 1_000_000);
        }
        let page: Vec<[String; 2]> =
            serde_json::from_slice(&run.files.page(999_900, PAGE_ROWS).unwrap()).unwrap();
        assert_eq!(page.len(), PAGE_ROWS as usize);
        assert!(page.iter().all(|row| row[1] == "tablebee"));

        let (run, writer) = run_pair();
        let before_cancel = Instant::now();
        tokio::join!(
            execute(
                &run,
                &session,
                "SELECT SLEEP(30)".into(),
                writer,
                None,
                false
            ),
            async {
                tokio::time::sleep(Duration::from_millis(300)).await;
                run.cancel.notify_one();
            },
        );
        {
            let status = run.status.lock().unwrap();
            assert!(status.state == RunState::Cancelled, "{:?}", status.message);
            assert!(status.session_reset);
            assert!(status.warning.is_none());
        }
        assert!(before_cancel.elapsed() < Duration::from_secs(8));

        let (run, writer) = run_pair();
        execute(&run, &session, "SELECT 42".into(), writer, None, false).await;
        assert!(run.status.lock().unwrap().state == RunState::Complete);
        assert_eq!(run.files.page(0, 1).unwrap(), br#"[["42"]]"#);
    }

    fn run_pair() -> (Arc<QueryRun>, ResultWriter) {
        let (files, writer) = ResultFiles::new().unwrap();
        (Arc::new(QueryRun::new(1, files)), writer)
    }
}
