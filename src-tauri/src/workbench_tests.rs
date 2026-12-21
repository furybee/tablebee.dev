use std::time::Duration;

use mysql_async::{prelude::Queryable, Opts};
use serde_json::{json, Value};

use crate::{
    catalog::{self, SchemaEdit, TableRef},
    database::ConnectionInput,
    export::{CsvExports, ExportSource},
    query_tools::Bindings,
    workspace::{self, Workspace},
};

async fn finished(state: &Workspace, id: u64) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status = workspace::query_status(state, id, 0).unwrap().unwrap();
            if !status.running() {
                return serde_json::to_value(status).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("query timed out")
}

async fn verify_mcp_query_read_only(mut input: ConnectionInput) {
    input.read_only = true;
    input.mcp_scoped = true;
    let state = Workspace::default();
    let info = workspace::connect(&state, input, "mcp-read-only".into())
        .await
        .unwrap();
    assert!(info.read_only);
    let read = workspace::start_query(&state, "SELECT 42 AS value".into(), None, None)
        .await
        .unwrap();
    let result = finished(&state, read).await;
    assert_eq!(result["state"], "complete", "{result}");
    let rows = workspace::read_page(&state, read, 0, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&rows).unwrap(),
        json!([["42"]])
    );
    let write = workspace::start_query(
        &state,
        "CREATE TEMPORARY TABLE bee_read_only_fixture (id INT)".into(),
        None,
        None,
    )
    .await
    .unwrap();
    let result = finished(&state, write).await;
    assert_eq!(result["state"], "error", "{result}");
    assert_eq!(result["message"]["code"], "readOnlyConnection", "{result}");
}

async fn ddl(state: &Workspace, session: u64, table: &TableRef, input: Value) {
    let edit: SchemaEdit = serde_json::from_value(input).unwrap();
    let preview = catalog::prepare_schema(state, session, table.clone(), &edit)
        .await
        .unwrap();
    let result = catalog::apply_schema(state, session, table.clone(), &edit, &preview)
        .await
        .unwrap();
    assert!(
        result.issue.is_none(),
        "{} → {:?}",
        preview.sql,
        result.issue
    );
}

async fn done(exports: &CsvExports) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status = serde_json::to_value(exports.status().unwrap()).unwrap();
            if status["state"] != "running" {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("export timed out")
}

async fn exercise_grid(state: &Workspace, session: u64, table: &TableRef) {
    let page = || {
        serde_json::from_value(json!({
            "table": table, "columns": ["label"], "filters": [], "page": 0, "perPage": 25,
            "sort": { "column": "id", "direction": "asc" },
        }))
        .unwrap()
    };
    let result =
        serde_json::to_value(catalog::table_page(state, session, page()).await.unwrap()).unwrap();
    assert_eq!(result["rows"], json!([["first"], ["second"]]));
    assert_eq!(result["editable"], json!([[true], [true]]));
    let key = result["keys"][0].clone();
    assert!(key.is_array());
    let duplicate = catalog::duplicate_row_values(
        state,
        session,
        table.clone(),
        serde_json::from_value(key.clone()).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(duplicate["label"].as_deref(), Some("first"));
    let changes = |previous: &str| {
        serde_json::from_value(json!([
        {"table": table, "change": {"action": "insert", "values": {"id": "9007199254740993", "label": "inserted"}}},
        {"table": table, "change": {"action": "update", "key": key, "column": "label", "previous": previous, "value": "O'Reilly"}},
        {"table": table, "change": {"action": "delete", "key": result["keys"][1]}},
    ])).unwrap()
    };
    let stale = catalog::apply_table_changes(state, session, changes("stale"))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(stale.code, crate::issue::IssueCode::ChangeConflict),
        "{stale}"
    );
    let outcome = catalog::apply_table_changes(state, session, changes("first"))
        .await
        .unwrap();
    assert_eq!(outcome.statements.len(), 3);
    let result =
        serde_json::to_value(catalog::table_page(state, session, page()).await.unwrap()).unwrap();
    assert_eq!(result["rows"], json!([["O'Reilly"], ["inserted"]]));
    let cell = catalog::table_cell(
        state,
        session,
        table.clone(),
        "label".into(),
        serde_json::from_value(key).unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(serde_json::to_value(cell).unwrap()["value"], "O'Reilly");
}

fn new_database(
    name: &str,
    encoding: Option<&str>,
    collation: Option<&str>,
) -> catalog::NewDatabase {
    serde_json::from_value(json!({ "name": name, "encoding": encoding, "collation": collation }))
        .unwrap()
}

async fn exercise_database_creation(state: &Workspace, session: u64) {
    use crate::{database::DatabaseEngine, issue::IssueCode};
    let engine = state.engine(session).unwrap();
    let suffix = uuid::Uuid::new_v4().simple();
    let name = if engine == DatabaseEngine::SingleStore {
        format!("tablebee_db_{suffix}")
    } else {
        format!("tablebee-db-{suffix}")
    };
    let (encoding, collation) = match engine {
        DatabaseEngine::Mysql => (Some("utf8mb4"), Some("utf8mb4_bin")),
        DatabaseEngine::Postgres => (Some("UTF8"), Some("C")),
        DatabaseEngine::SingleStore => (None, None),
        DatabaseEngine::Sqlite => unreachable!(),
    };
    let options =
        serde_json::to_value(catalog::database_options(state, session).await.unwrap()).unwrap();
    if let Some(encoding) = encoding {
        assert!(options["encodings"]
            .as_array()
            .unwrap()
            .contains(&json!(encoding)));
        assert!(options["collations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == collation.unwrap()));
    } else {
        assert_eq!(options, json!({ "encodings": [], "collations": [] }));
    }

    let invalid =
        catalog::create_database(state, session, new_database(" ", encoding, collation), None)
            .await
            .err()
            .unwrap();
    assert!(matches!(invalid.code, IssueCode::InvalidDatabaseName));
    if engine == DatabaseEngine::SingleStore {
        for invalid_name in ["1fixture", "fixture-db", "fixture café"] {
            let invalid = catalog::create_database(
                state,
                session,
                new_database(invalid_name, None, None),
                None,
            )
            .await
            .err()
            .unwrap();
            assert!(matches!(
                invalid.code,
                IssueCode::InvalidSingleStoreDatabaseName
            ));
        }
    }
    let invalid = catalog::create_database(
        state,
        session,
        new_database(&name, Some("invalid"), collation),
        None,
    )
    .await
    .err()
    .unwrap();
    assert!(matches!(invalid.code, IssueCode::InvalidDatabaseOptions));

    let database = new_database(&name, encoding, collation);
    let preview = catalog::prepare_database(state, session, &database)
        .await
        .unwrap();
    let created = catalog::create_database(state, session, database, Some(&preview))
        .await
        .unwrap();
    assert_eq!(created.sql, preview);
    assert!(
        created.issue.is_none(),
        "{} → {:?}",
        created.sql,
        created.issue
    );
    let duplicate = catalog::create_database(
        state,
        session,
        new_database(&name, encoding, collation),
        None,
    )
    .await
    .unwrap();
    assert!(duplicate.issue.is_some());

    if engine == DatabaseEngine::Postgres {
        let conn = state.open_postgres(session).await.unwrap();
        let row = conn
            .client
            .query_one("SELECT pg_encoding_to_char(encoding)::text, datcollate::text FROM pg_database WHERE datname::text = $1", &[&name])
            .await
            .unwrap();
        assert_eq!(row.get::<_, String>(0), encoding.unwrap());
        assert_eq!(row.get::<_, String>(1), collation.unwrap());
        conn.client
            .execute(
                &format!(
                    "DROP DATABASE {}",
                    crate::database::postgres::identifier(&name)
                ),
                &[],
            )
            .await
            .unwrap();
    } else {
        let mut conn = state.open_active(session).await.unwrap();
        let settings: Option<(String, String)> = conn
            .exec_first("SELECT DEFAULT_CHARACTER_SET_NAME, DEFAULT_COLLATION_NAME FROM information_schema.SCHEMATA WHERE BINARY SCHEMA_NAME = BINARY ?", (&name,))
            .await
            .unwrap();
        let settings = settings.expect("created database is visible");
        if let (Some(encoding), Some(collation)) = (encoding, collation) {
            assert_eq!(settings, (encoding.into(), collation.into()));
        }
        conn.query_drop(format!("DROP DATABASE {}", catalog::identifier(&name)))
            .await
            .unwrap();
    }
}

async fn transfer_sql(
    state: &Workspace,
    session: u64,
    engine: crate::database::DatabaseEngine,
    sql: String,
) {
    use crate::database::DatabaseEngine::*;
    match engine {
        Postgres => state
            .open_postgres(session)
            .await
            .unwrap()
            .client
            .batch_execute(&sql)
            .await
            .unwrap(),
        Sqlite => state
            .sqlite_options(session)
            .unwrap()
            .write(move |conn| {
                conn.execute_batch(&sql)?;
                Ok(())
            })
            .await
            .unwrap(),
        _ => state
            .open_active(session)
            .await
            .unwrap()
            .query_drop(&sql)
            .await
            .unwrap(),
    }
}

async fn exercise_transfers(state: &Workspace, session: u64, schema: &str) {
    use crate::{database::DatabaseEngine, export::SqlMode, transfer::identifier};
    let engine = state.engine(session).unwrap();
    let table = TableRef {
        schema: schema.into(),
        name: format!("bee_transfer_{}", uuid::Uuid::new_v4().simple()),
    };
    let qualified = format!(
        "{}.{}",
        identifier(schema, engine),
        identifier(&table.name, engine)
    );
    transfer_sql(state, session, engine, format!("CREATE TABLE {qualified} (id BIGINT PRIMARY KEY, label VARCHAR(100), note VARCHAR(100))")).await;
    let csv = "id,label,note\r\n9007199254740993,\"A,\"\"B\"\"\",\\N\r\n9007199254740994,\"another\",\"\\N\"\r\n";
    let invalid = serde_json::from_value(json!({
        "table": table, "separator": "comma", "csv": format!("{csv}oops,wrong,\\N\r\n")
    }))
    .unwrap();
    let invalid = catalog::preview_csv_import(state, session, invalid)
        .await
        .unwrap();
    assert_eq!(invalid.rejected.len(), 1);
    assert!(invalid.changes(&table).is_err());
    let input = serde_json::from_value(json!({ "table": table, "separator": "comma", "csv": csv }))
        .unwrap();
    let preview = catalog::preview_csv_import(state, session, input)
        .await
        .unwrap();
    assert_eq!(preview.row_count, 2);
    assert!(preview.rejected.is_empty());
    catalog::apply_table_changes(state, session, preview.changes(&table).unwrap())
        .await
        .unwrap();
    let page_for = |table: &TableRef| {
        serde_json::from_value(json!({
            "table": table, "columns": [], "filters": [],
            "sort": { "column": "id", "direction": "asc" }, "page": 0, "perPage": 25
        }))
        .unwrap()
    };
    let page = || page_for(&table);
    let data =
        serde_json::to_value(catalog::table_page(state, session, page()).await.unwrap()).unwrap();
    let copy =
        serde_json::from_value(json!({ "table": table, "keys": data["keys"], "format": "json" }))
            .unwrap();
    let copied: Value =
        serde_json::from_str(&catalog::copy_rows(state, session, copy).await.unwrap()).unwrap();
    assert_eq!(
        copied[0],
        json!({ "id": "9007199254740993", "label": "A,\"B\"", "note": null })
    );
    assert_eq!(copied[1]["note"], "\\N");
    let copy = serde_json::from_value(
        json!({ "table": table, "keys": [data["keys"][0]], "format": "insert" }),
    )
    .unwrap();
    let insert = catalog::copy_rows(state, session, copy).await.unwrap();
    assert!(insert.starts_with(&format!("INSERT INTO {qualified}")));

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("data.sql");
    let exports = CsvExports::default();
    let json_path = directory.path().join("data.json");
    exports
        .start(
            state.clone(),
            session,
            ExportSource::JsonTable { request: page() },
            json_path.clone(),
        )
        .unwrap();
    let status = done(&exports).await;
    assert_eq!(status["state"], "complete", "{status}");
    assert_eq!(status["rows"], 2);
    let json: Value = serde_json::from_slice(&std::fs::read(json_path).unwrap()).unwrap();
    assert_eq!(json, copied);

    let drop_path = directory.path().join("drop.sql");
    exports
        .start(
            state.clone(),
            session,
            ExportSource::SqlTable {
                request: page(),
                contents: crate::export::SqlContents {
                    mode: None,
                    drop_existing: true,
                },
            },
            drop_path.clone(),
        )
        .unwrap();
    let status = done(&exports).await;
    assert_eq!(status["state"], "complete", "{status}");
    let drop_sql = std::fs::read_to_string(drop_path).unwrap();
    let drop_name = if engine == DatabaseEngine::Postgres {
        qualified.clone()
    } else {
        identifier(&table.name, engine)
    };
    assert!(drop_sql.contains(&format!("DROP TABLE IF EXISTS {drop_name};")));
    assert!(!drop_sql.contains("CREATE TABLE"));
    assert!(!drop_sql.contains("INSERT INTO"));

    exports
        .start(
            state.clone(),
            session,
            ExportSource::SqlTable {
                request: page(),
                contents: crate::export::SqlContents {
                    mode: Some(SqlMode::Data),
                    drop_existing: false,
                },
            },
            path.clone(),
        )
        .unwrap();
    let exported = done(&exports).await;
    assert_eq!(exported["state"], "complete", "{exported}");
    assert_eq!(exported["rows"], 2);
    let sql = std::fs::read_to_string(path).unwrap();
    transfer_sql(state, session, engine, format!("DELETE FROM {qualified}")).await;
    if matches!(engine, DatabaseEngine::Mysql | DatabaseEngine::SingleStore) {
        for line in sql.lines() {
            let mut conn = state.open_active(session).await.unwrap();
            conn.query_drop(format!("USE {}", identifier(schema, engine)))
                .await
                .unwrap();
            conn.query_drop(line).await.unwrap();
        }
    } else {
        transfer_sql(state, session, engine, sql).await;
    }
    let restored =
        serde_json::to_value(catalog::table_page(state, session, page()).await.unwrap()).unwrap();
    assert_eq!(restored["rows"], data["rows"]);
    if engine == DatabaseEngine::Sqlite {
        let path = directory.path().join("restore.sql");
        exports
            .start(
                state.clone(),
                session,
                ExportSource::SqlTable {
                    request: page(),
                    contents: crate::export::SqlContents {
                        mode: Some(SqlMode::Both),
                        drop_existing: true,
                    },
                },
                path.clone(),
            )
            .unwrap();
        let status = done(&exports).await;
        assert_eq!(status["state"], "complete", "{status}");
        let sql = std::fs::read_to_string(path).unwrap();
        assert!(sql.find("DROP TABLE").unwrap() < sql.find("CREATE TABLE").unwrap());
        transfer_sql(state, session, engine, sql).await;
        let restored =
            serde_json::to_value(catalog::table_page(state, session, page()).await.unwrap())
                .unwrap();
        assert_eq!(restored["rows"], data["rows"]);
    }
    if engine != DatabaseEngine::Sqlite {
        if let Ok(directory) = std::env::var("TABLEBEE_TEST_DUMP_OUTPUT") {
            let path = std::path::Path::new(&directory).join(format!("{engine:?}.sql"));
            exports
                .start(
                    state.clone(),
                    session,
                    ExportSource::Dump {
                        database: None,
                        tables: vec![table.clone()],
                        mode: SqlMode::Both,
                    },
                    path.clone(),
                )
                .unwrap();
            let status = done(&exports).await;
            assert_eq!(status["state"], "complete", "{status}");
            let dump = std::fs::read_to_string(path).unwrap();
            assert!(dump.contains("CREATE TABLE") && dump.contains("9007199254740993"));
        }
    }
    if engine == DatabaseEngine::Sqlite {
        let path = directory.path().join("snapshot.sqlite");
        exports
            .start(
                state.clone(),
                session,
                ExportSource::Dump {
                    database: None,
                    tables: vec![],
                    mode: SqlMode::Both,
                },
                path.clone(),
            )
            .unwrap();
        let status = done(&exports).await;
        assert_eq!(status["state"], "complete", "{status}");
        let replica = rusqlite::Connection::open(path).unwrap();
        let count: i64 = replica
            .query_row(&format!("SELECT COUNT(*) FROM {qualified}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 2);
    }
    use catalog::{apply_table_action, prepare_table_action, TableAction};
    let copy = TableRef {
        schema: schema.to_owned(),
        name: format!("{}_copy", table.name),
    };
    let clone = TableAction::Clone {
        name: copy.name.clone(),
        data: true,
    };
    let preview = prepare_table_action(state, session, table.clone(), &clone)
        .await
        .unwrap();
    let outcome = apply_table_action(state, session, table.clone(), &clone, &preview)
        .await
        .unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    let copy_rows = || async {
        serde_json::to_value(
            catalog::table_page(state, session, page_for(&copy))
                .await
                .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(copy_rows().await["rows"], data["rows"]);
    let truncate = TableAction::Truncate;
    let preview = prepare_table_action(state, session, copy.clone(), &truncate)
        .await
        .unwrap();
    let outcome = apply_table_action(state, session, copy.clone(), &truncate, &preview)
        .await
        .unwrap();
    assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
    assert_eq!(copy_rows().await["rows"], json!([]));
    let drop = TableAction::Drop;
    for target in [copy, table] {
        let preview = prepare_table_action(state, session, target.clone(), &drop)
            .await
            .unwrap();
        let outcome = apply_table_action(state, session, target.clone(), &drop, &preview)
            .await
            .unwrap();
        assert!(outcome.issue.is_none(), "{:?}", outcome.issue);
        assert!(catalog::table_structure(state, session, target)
            .await
            .is_err());
    }
}

async fn exercise_access(state: &Workspace, session: u64, scope: &str) {
    use crate::{
        accounts::{self, AccessKind},
        database::DatabaseEngine,
    };
    let engine = state.engine(session).unwrap();
    let host = if engine == DatabaseEngine::Postgres {
        ""
    } else {
        "%"
    };
    let suffix = uuid::Uuid::new_v4().simple().to_string()[..10].to_owned();
    let account = json!({ "user": format!("bee'u_{suffix}"), "host": host });
    let role = json!({ "user": format!("beer_{suffix}"), "host": if engine == DatabaseEngine::Mysql { "%" } else { "" } });
    let group = json!({ "user": format!("beeg_{suffix}"), "host": "" });
    let account_model = || serde_json::from_value(account.clone()).unwrap();
    let role_model = || serde_json::from_value(role.clone()).unwrap();
    let group_model = || serde_json::from_value(group.clone()).unwrap();
    let options = json!({ "locked": false, "resources": { "queries": 0, "updates": 0, "connections": 0, "simultaneous": 0 }});
    let password = "Local fixture '1\test!";
    let role_saved = accounts::edit_account(state, session, serde_json::from_value(json!({
        "action": "save", "original": null, "account": account, "password": password, "before": options, "options": options, "grants": [],
    })).unwrap()).await.unwrap();
    let status = serde_json::to_value(&role_saved).unwrap();
    assert_eq!(status["completed"], 1, "{status}");
    assert!(status["journal"][0]["sql"]
        .as_str()
        .unwrap()
        .contains("[REDACTED]"));
    assert!(!status.to_string().contains(password));
    let listed = serde_json::to_value(
        accounts::list_accounts(state, session, suffix.clone(), 0)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(listed["accounts"].as_array().unwrap().contains(&account));
    let connection = state.current_connection().unwrap();
    let login = serde_json::from_value(json!({
        "engine": engine, "name": "Test login", "host": connection.host, "port": connection.port,
        "user": account["user"], "password": password, "database": if engine == DatabaseEngine::Postgres { connection.database.as_str() } else { "" },
        "tls": connection.tls, "tlsCa": connection.tls_ca,
    })).unwrap();
    workspace::test_connection(login).await.unwrap();
    let permission = if engine == DatabaseEngine::Postgres {
        "USAGE"
    } else {
        "SELECT"
    };
    for (before, after) in [(vec![], vec![permission]), (vec![permission], vec![])] {
        let outcome = accounts::edit_account(state, session, serde_json::from_value(json!({
            "action": "save", "original": account, "account": account, "password": null, "before": options, "options": options,
            "grants": [{ "schema": scope, "before": before, "after": after }],
        })).unwrap()).await.unwrap();
        let status = serde_json::to_value(outcome).unwrap();
        assert!(status["failure"].is_null(), "{status}");
        let detail = accounts::account_detail(state, session, account_model())
            .await
            .unwrap();
        let detail = serde_json::to_value(detail).unwrap();
        if after.is_empty() {
            assert!(detail["schemas"][scope]
                .as_array()
                .is_none_or(|rights| !rights.contains(&json!(permission))));
        } else {
            assert_eq!(detail["schemas"][scope], json!([permission]));
        }
    }
    let created = accounts::edit_access(
        state,
        session,
        AccessKind::Role,
        serde_json::from_value(json!({
            "action": "create", "principal": role,
        }))
        .unwrap(),
    )
    .await
    .unwrap();
    let status = serde_json::to_value(created).unwrap();
    assert!(status["failure"].is_null(), "{status}");
    let listed = serde_json::to_value(
        accounts::list_access(state, session, AccessKind::Role, suffix.to_uppercase(), 0)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(listed["entries"], json!([role]));
    let member = if engine == DatabaseEngine::SingleStore {
        let outcome = accounts::edit_access(
            state,
            session,
            AccessKind::Group,
            serde_json::from_value(json!({
                "action": "create", "principal": group,
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        let status = serde_json::to_value(outcome).unwrap();
        assert!(status["failure"].is_null(), "{status}");
        for (page, entries) in [(0, json!([group])), (1, json!([]))] {
            let listed = serde_json::to_value(
                accounts::list_access(
                    state,
                    session,
                    AccessKind::Group,
                    suffix.to_uppercase(),
                    page,
                )
                .await
                .unwrap(),
            )
            .unwrap();
            assert_eq!(listed, json!({ "entries": entries, "hasNext": false }));
        }
        let outcome = accounts::edit_access(
            state,
            session,
            AccessKind::Group,
            serde_json::from_value(json!({
                "action": "membership", "principal": group, "member": account, "enabled": true,
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        let status = serde_json::to_value(outcome).unwrap();
        assert!(status["failure"].is_null(), "{status}");
        let data = serde_json::to_value(
            accounts::access_detail(state, session, AccessKind::Group, group_model())
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(data["members"], json!([account]));
        group.clone()
    } else {
        account.clone()
    };
    let grants = |before: Vec<&str>, after: Vec<&str>| {
        serde_json::from_value(json!({
        "action": "grants", "principal": role, "grants": [{ "schema": scope, "before": before, "after": after }],
    })).unwrap()
    };
    let outcome = accounts::edit_access(
        state,
        session,
        AccessKind::Role,
        grants(vec![], vec![permission]),
    )
    .await
    .unwrap();
    let status = serde_json::to_value(outcome).unwrap();
    assert!(status["failure"].is_null(), "{status}");
    for enabled in [true, false] {
        let outcome = accounts::edit_access(
            state,
            session,
            AccessKind::Role,
            serde_json::from_value(json!({
                "action": "membership", "principal": role, "member": member, "enabled": enabled,
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        let status = serde_json::to_value(outcome).unwrap();
        assert!(status["failure"].is_null(), "{status}");
        let data = serde_json::to_value(
            accounts::access_detail(state, session, AccessKind::Role, role_model())
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            data["members"],
            if enabled { json!([member]) } else { json!([]) }
        );
        assert_eq!(data["permissions"]["schemas"][scope], json!([permission]));
        if engine == DatabaseEngine::SingleStore {
            let data = serde_json::to_value(
                accounts::access_detail(state, session, AccessKind::Group, group_model())
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                data["roles"],
                if enabled {
                    json!([role["user"]])
                } else {
                    json!([])
                }
            );
        }
    }
    let outcome = accounts::edit_access(
        state,
        session,
        AccessKind::Role,
        grants(vec![permission], vec![]),
    )
    .await
    .unwrap();
    let status = serde_json::to_value(outcome).unwrap();
    assert!(status["failure"].is_null(), "{status}");
    let mut principals = vec![(AccessKind::Role, role_model())];
    if engine == DatabaseEngine::SingleStore {
        principals.push((AccessKind::Group, group_model()));
    }
    for (kind, principal) in principals {
        let outcome = accounts::edit_access(
            state,
            session,
            kind,
            crate::accounts::AccessEdit::Delete { principal },
        )
        .await
        .unwrap();
        let status = serde_json::to_value(outcome).unwrap();
        assert!(status["failure"].is_null(), "{status}");
    }
    let outcome = accounts::edit_account(
        state,
        session,
        crate::accounts::AccountEdit::Delete {
            account: account_model(),
        },
    )
    .await
    .unwrap();
    let status = serde_json::to_value(outcome).unwrap();
    assert!(status["failure"].is_null(), "{status}");
}

#[tokio::test]
#[ignore = "requires a disposable PostgreSQL server; see README"]
async fn connects_to_postgres_and_streams_queries() {
    let url = std::env::var("TABLEBEE_TEST_POSTGRES_URL").unwrap();
    let opts: tokio_postgres::Config = url.parse().unwrap();
    let tokio_postgres::config::Host::Tcp(host) = &opts.get_hosts()[0] else {
        panic!("use a TCP host")
    };
    let ca = std::env::var("TABLEBEE_TEST_POSTGRES_CA").ok();
    let input: ConnectionInput = serde_json::from_value(json!({
        "engine": "postgres", "name": "PostgreSQL fixture", "host": host,
        "port": opts.get_ports().first().copied().unwrap_or(5432), "user": opts.get_user(),
        "password": std::str::from_utf8(opts.get_password().unwrap()).unwrap(),
        "database": opts.get_dbname(), "tls": ca.is_some(), "tlsCa": ca,
    }))
    .unwrap();
    let version = workspace::test_connection(input.clone()).await.unwrap();
    verify_mcp_query_read_only(input.clone()).await;
    let state = Workspace::default();
    let connection = workspace::connect(&state, input, "postgres-fixture".into())
        .await
        .unwrap();
    let session = connection.session_id;
    assert_eq!(connection.version, version);
    assert_eq!(connection.database, opts.get_dbname().unwrap());
    assert_eq!(connection.engine, crate::database::DatabaseEngine::Postgres);

    let schema = format!("bee_{}", uuid::Uuid::new_v4().simple());
    let admin = state.open_postgres(session).await.unwrap();
    assert_eq!(
        admin
            .client
            .query_one(
                "SELECT ssl FROM pg_catalog.pg_stat_ssl WHERE pid = pg_catalog.pg_backend_pid()",
                &[]
            )
            .await
            .unwrap()
            .get::<_, bool>(0),
        connection.tls,
    );
    admin.client.batch_execute(&format!(
        "CREATE SCHEMA {schema};
         CREATE TABLE {schema}.parent (id bigint PRIMARY KEY);
         INSERT INTO {schema}.parent VALUES (1), (2);
         CREATE TABLE {schema}.\"Order\" (
           id bigint PRIMARY KEY REFERENCES {schema}.parent ON DELETE CASCADE,
           label text, amount numeric(24, 4));
         INSERT INTO {schema}.\"Order\" VALUES (1, NULL, 1.7000), (2, 'second', 9007199254740993.0001);
         CREATE FUNCTION {schema}.add_one(n integer) RETURNS integer LANGUAGE sql AS $$ SELECT n + 1 $$;"
    )).await.unwrap();
    let target = workspace::query_target(&state).await.unwrap();
    let changed = workspace::start_query_with_bindings(
        &state,
        format!("SET search_path TO {schema}"),
        None,
        Some(&target),
        None,
    )
    .unwrap();
    assert_eq!(finished(&state, changed).await["state"], "complete");
    assert_eq!(
        state.current_connection().unwrap().schema.as_deref(),
        Some(schema.as_str())
    );
    workspace::activate_database(&state, session, schema.clone())
        .await
        .unwrap();
    assert_eq!(
        workspace::query_target(&state)
            .await
            .unwrap()
            .schema
            .as_deref(),
        Some(schema.as_str())
    );
    let objects = workspace::list_objects(&state, None).await.unwrap();
    assert!(objects.schemas.contains(&schema));
    assert!(objects.objects.iter().any(|object| object.name == "Order"));
    let routine = objects
        .routines
        .into_iter()
        .find(|routine| routine.name == "add_one")
        .unwrap();
    let definition = catalog::routine_definition(&state, session, routine)
        .await
        .unwrap();
    assert!(serde_json::to_value(definition).unwrap()["sql"]
        .as_str()
        .unwrap()
        .contains("SELECT n + 1"));
    let table = TableRef {
        schema: schema.clone(),
        name: "Order".into(),
    };
    let structure = serde_json::to_value(
        catalog::table_structure(&state, session, table.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structure["fields"][0]["kind"], "bigint");
    assert_eq!(structure["fields"][0]["primary"], true);
    assert_eq!(structure["foreignKeys"][0]["referencedTable"], "parent");
    assert_eq!(structure["foreignKeys"][0]["onDelete"], "CASCADE");
    let page = || {
        serde_json::from_value(json!({
            "table": table, "columns": ["id", "amount"], "page": 0, "perPage": 1,
            "filters": [{ "column": "id", "operator": "ge", "value": "1", "second": "" }],
            "sort": { "column": "id", "direction": "desc" },
        }))
        .unwrap()
    };
    let result = catalog::table_page(&state, session, page()).await.unwrap();
    let result = serde_json::to_value(result).unwrap();
    assert_eq!(result["rows"], json!([["2", "9007199254740993.0001"]]));
    assert_eq!(result["hasNext"], true);

    let query = workspace::start_query(
        &state,
        "SELECT id, label, amount FROM \"Order\" ORDER BY id; SELECT generate_series(1, 150)"
            .into(),
        None,
        None,
    )
    .await
    .unwrap();
    let status = finished(&state, query).await;
    assert_eq!(status["state"], "complete", "{status}");
    assert_eq!(status["sets"][0]["rowCount"], 2);
    assert_eq!(status["sets"][1]["rowCount"], 150);
    let first = workspace::read_page(&state, query, 0, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&first).unwrap()[0],
        json!(["1", null, "1.7000"])
    );
    let plan = crate::query_tools::explain(
        &state,
        session,
        "SELECT * FROM \"Order\"".into(),
        Bindings::new(),
    )
    .await
    .unwrap();
    assert!(plan[0]["Plan"].is_object());
    let exports = CsvExports::default();
    let temp = tempfile::tempdir().unwrap();
    let csv = temp.path().join("postgres.csv");
    exports
        .start(
            state.clone(),
            session,
            ExportSource::Table { request: page() },
            csv.clone(),
        )
        .unwrap();
    let result = done(&exports).await;
    assert_eq!(result["state"], "complete", "{result}");
    assert!(std::fs::read_to_string(csv)
        .unwrap()
        .contains("9007199254740993.0001"));

    let slow = workspace::start_query(&state, "SELECT pg_sleep(20)".into(), None, None)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(150)).await;
    workspace::cancel_query(&state, slow).unwrap();
    assert_eq!(finished(&state, slow).await["state"], "cancelled");
    let resumed =
        workspace::start_query(&state, "SELECT count(*) FROM \"Order\"".into(), None, None)
            .await
            .unwrap();
    assert_eq!(finished(&state, resumed).await["state"], "complete");
    admin
        .client
        .batch_execute(&format!(
            "CREATE TABLE {schema}.review_grid (id bigint PRIMARY KEY, label text);
        INSERT INTO {schema}.review_grid VALUES (1, 'first'), (2, 'second')"
        ))
        .await
        .unwrap();
    exercise_grid(
        &state,
        session,
        &TableRef {
            schema: schema.clone(),
            name: "review_grid".into(),
        },
    )
    .await;
    exercise_database_creation(&state, session).await;
    exercise_transfers(&state, session, &schema).await;
    exercise_access(&state, session, &schema).await;
    admin
        .client
        .batch_execute(&format!("DROP SCHEMA {schema} CASCADE"))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a disposable SingleStore server; see README"]
async fn connects_to_singlestore_and_browses_streamed_rows() {
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_SINGLESTORE_URL").unwrap()).unwrap();
    let schema = options.db_name().unwrap();
    let ca = std::env::var("TABLEBEE_TEST_SINGLESTORE_CA").ok();
    let input: ConnectionInput = serde_json::from_value(json!({
        "engine": "singlestore", "name": "SingleStore fixture",
        "host": options.ip_or_hostname(), "user": options.user(), "password": options.pass(),
        "port": options.tcp_port(), "database": schema, "tls": ca.is_some(), "tlsCa": ca,
    }))
    .unwrap();
    let version = workspace::test_connection(input.clone()).await.unwrap();
    let (active_options, _) = crate::database::options(&input).await.unwrap();
    let mut setup = crate::database::open(active_options).await.unwrap();
    let table = TableRef {
        schema: schema.to_owned(),
        name: format!("bee_{}", uuid::Uuid::new_v4().simple()),
    };
    setup
        .query_drop(format!(
            "CREATE ROWSTORE TABLE {} (id BIGINT PRIMARY KEY, label VARCHAR(50))",
            table.name
        ))
        .await
        .unwrap();
    setup
        .query_drop(format!(
            "INSERT INTO {} VALUES (1, 'first'), (2, 'second')",
            table.name
        ))
        .await
        .unwrap();

    verify_mcp_query_read_only(input.clone()).await;
    let state = Workspace::default();
    let connection = workspace::connect(&state, input, "singlestore-fixture".into())
        .await
        .unwrap();
    assert_eq!(
        connection.engine,
        crate::database::DatabaseEngine::SingleStore
    );
    assert_eq!(connection.version, version);
    let session = connection.session_id;
    let catalog = workspace::list_objects(&state, None).await.unwrap();
    assert!(catalog.schemas.iter().any(|name| name == schema));
    assert!(catalog.objects.iter().any(|item| item.name == table.name));
    let fields = workspace::list_columns(&state, schema.into(), table.name.clone())
        .await
        .unwrap();
    assert_eq!(fields, ["id", "label"]);

    let structure = serde_json::to_value(
        catalog::table_structure(&state, session, table.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structure["writable"], true);
    assert!(structure["ddl"].as_str().unwrap().contains(&table.name));
    let page = || {
        serde_json::from_value(json!({
            "table": table, "columns": [], "filters": [], "page": 0, "perPage": 1,
            "sort": { "column": "id", "direction": "desc" },
        }))
        .unwrap()
    };
    let browsed =
        serde_json::to_value(catalog::table_page(&state, session, page()).await.unwrap()).unwrap();
    assert_eq!(browsed["rows"], json!([["2", "second"]]));
    assert_eq!(browsed["hasNext"], true);

    let sql = format!(
        "SELECT id, label FROM {} WHERE id > :id ORDER BY id",
        table.name
    );
    let params = Bindings::from([("id".into(), Some("1".into()))]);
    let query = workspace::start_query(&state, sql.clone(), None, Some(params.clone()))
        .await
        .unwrap();
    let status = finished(&state, query).await;
    assert_eq!(status["state"], "complete", "{status}");
    let bytes = workspace::read_page(&state, query, 0, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!([["2", "second"]])
    );
    let plan = crate::query_tools::explain(&state, session, sql, params)
        .await
        .unwrap();
    assert!(plan.is_object() || plan.is_array(), "{plan}");
    let exports = CsvExports::default();
    let destination = tempfile::tempdir().unwrap();
    let cached = destination.path().join("cached.csv");
    exports
        .start(
            state.clone(),
            session,
            ExportSource::Cached { id: query, set: 0 },
            cached.clone(),
        )
        .unwrap();
    let result = done(&exports).await;
    assert_eq!(result["state"], "complete", "{result}");
    assert!(std::fs::read_to_string(cached).unwrap().contains("second"));
    let table_csv = destination.path().join("table.csv");
    exports
        .start(
            state.clone(),
            session,
            ExportSource::Table { request: page() },
            table_csv.clone(),
        )
        .unwrap();
    let result = done(&exports).await;
    assert_eq!(result["state"], "complete", "{result}");
    assert_eq!(result["rows"], 2);
    assert!(matches!(
        state.begin_mutation(session),
        Err(crate::issue::Issue {
            code: crate::issue::IssueCode::MysqlOnly,
            ..
        })
    ));

    exercise_grid(&state, session, &table).await;
    exercise_database_creation(&state, session).await;
    exercise_transfers(&state, session, schema).await;
    exercise_access(&state, session, schema).await;
    let profile = workspace::activate_profile(&state, "singlestore-fixture".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(profile.version, version);
    assert_ne!(profile.session_id, session);
    setup
        .query_drop(format!("DROP TABLE {}", table.name))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a disposable MySQL server; see README"]
async fn schema_plans_csv_cell_reads_and_read_only_profiles() {
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let schema = options.db_name().unwrap();
    let mut admin = crate::database::open(options.clone()).await.unwrap();
    let config = |read_only| -> ConnectionInput {
        serde_json::from_value(json!({
            "name": "Workbench fixture", "host": options.ip_or_hostname(), "user": options.user(),
            "password": options.pass(), "port": options.tcp_port(), "database": schema, "tls": false,
            "readOnly": read_only,
        })).unwrap()
    };
    let workspace = Workspace::default();
    let connection = workspace::connect(&workspace, config(false), "writer".into())
        .await
        .unwrap();
    let session = connection.session_id;
    exercise_database_creation(&workspace, session).await;
    exercise_transfers(&workspace, session, schema).await;
    exercise_access(&workspace, session, &schema).await;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let parent = TableRef {
        schema: schema.to_owned(),
        name: format!("bee_parent_{suffix}"),
    };
    let child = TableRef {
        schema: schema.to_owned(),
        name: format!("bee_child_{suffix}"),
    };
    let foreign_key = format!("bee_fk_{suffix}");
    let id = json!({ "name": "id", "dataType": "BIGINT UNSIGNED", "nullable": false, "default": { "kind": "none" } });
    ddl(
        &workspace,
        session,
        &parent,
        json!({ "action": "createTable", "columns": [id], "primary": ["id"] }),
    )
    .await;
    ddl(
        &workspace,
        session,
        &child,
        json!({ "action": "createTable", "columns": [id], "primary": ["id"] }),
    )
    .await;
    ddl(&workspace, session, &child, json!({ "action": "addColumn", "column": {
        "name": "parent_id", "dataType": "BIGINT UNSIGNED", "nullable": true, "default": { "kind": "null" }
    }})).await;
    ddl(
        &workspace,
        session,
        &child,
        json!({ "action": "addColumn", "column": {
            "name": "notes", "dataType": "TEXT", "nullable": true, "default": { "kind": "none" }
        }}),
    )
    .await;
    ddl(&workspace, session, &child, json!({ "action": "modifyColumn", "original": "notes", "column": {
        "name": "description", "dataType": "TEXT", "nullable": true, "default": { "kind": "none" }, "comment": "Work notes"
    }})).await;
    ddl(&workspace, session, &child, json!({
        "action": "addForeignKey", "name": foreign_key, "columns": ["parent_id"], "referencedTable": parent,
        "referencedColumns": ["id"], "onDelete": "setNull", "onUpdate": "cascade"
    })).await;
    let structure = serde_json::to_value(
        catalog::table_structure(&workspace, session, child.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structure["foreignKeys"][0]["name"], foreign_key);
    assert_eq!(structure["foreignKeys"][0]["referencedTable"], parent.name);
    admin
        .query_drop(format!("INSERT INTO {} VALUES (1)", parent.name))
        .await
        .unwrap();
    let long_value = format!("Notes, \"quoted\"\n{}\nend", "à".repeat(2200));
    admin
        .exec_drop(
            format!(
                "INSERT INTO {} VALUES (1, 1, ?), (2, NULL, NULL)",
                child.name
            ),
            (&long_value,),
        )
        .await
        .unwrap();
    let detail = serde_json::to_value(
        catalog::table_cell(
            &workspace,
            session,
            child.clone(),
            "description".to_owned(),
            vec![catalog::KeyValue::UInt("1".to_owned())],
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(detail["value"], long_value);
    assert_eq!(detail["clipped"], false);
    let copy_key = |id: &str| vec![catalog::KeyValue::UInt(id.to_owned())];
    let values = catalog::duplicate_row_values(&workspace, session, child.clone(), copy_key("1"))
        .await
        .unwrap();
    assert!(!values.contains_key("id"));
    assert_eq!(values["parent_id"].as_deref(), Some("1"));
    assert_eq!(values["description"].as_deref(), Some(long_value.as_str()));
    let values = catalog::duplicate_row_values(&workspace, session, child.clone(), copy_key("2"))
        .await
        .unwrap();
    assert_eq!(values["parent_id"], None);
    assert_eq!(values["description"], None);

    let parameters = Bindings::from([("id".into(), Some("1".into()))]);
    let query = format!("SELECT description FROM {} WHERE id = :id", child.name);
    let explain =
        crate::query_tools::explain(&workspace, session, query.clone(), parameters.clone())
            .await
            .unwrap();
    assert_eq!(explain["query_block"]["table"]["key"], "PRIMARY");
    let run = workspace::start_query(&workspace, query.clone(), None, Some(parameters.clone()))
        .await
        .unwrap();
    assert_eq!(finished(&workspace, run).await["sets"][0]["rowCount"], 1);

    let dir = tempfile::tempdir().unwrap();
    let exports = CsvExports::default();
    let path = dir.path().join("full.csv");
    exports
        .start(
            workspace.clone(),
            session,
            ExportSource::Query {
                sql: query,
                parameters,
            },
            path.clone(),
        )
        .unwrap();
    let status = done(&exports).await;
    assert_eq!(status["state"], "complete", "{status}");
    assert_eq!(status["rows"], 1);
    let csv = std::fs::read_to_string(path).unwrap();
    assert_eq!(
        csv,
        format!(
            "\"description\"\r\n\"{}\"\r\n",
            long_value.replace('"', "\"\"")
        )
    );
    let path = dir.path().join("cached.csv");
    exports
        .start(
            workspace.clone(),
            session,
            ExportSource::Cached { id: run, set: 0 },
            path.clone(),
        )
        .unwrap();
    let status = done(&exports).await;
    assert_eq!(status["containsPreviews"], true);
    assert!(std::fs::read_to_string(path).unwrap().contains('…'));
    let path = dir.path().join("table.csv");
    let request = serde_json::from_value(json!({
        "table": child, "columns": ["description"], "filters": [{ "column": "id", "operator": "eq", "value": "2", "second": "" }],
        "page": 99, "perPage": 1
    })).unwrap();
    exports
        .start(
            workspace.clone(),
            session,
            ExportSource::Table { request },
            path.clone(),
        )
        .unwrap();
    assert_eq!(done(&exports).await["rows"], 1);
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "\"description\"\r\n\\N\r\n"
    );

    let path = dir.path().join("cancelled.csv");
    let start = serde_json::to_value(
        exports
            .start(
                workspace.clone(),
                session,
                ExportSource::Query {
                    sql: "SELECT SLEEP(10)".into(),
                    parameters: Bindings::new(),
                },
                path.clone(),
            )
            .unwrap(),
    )
    .unwrap();
    exports.cancel(start["id"].as_str().unwrap()).unwrap();
    assert_eq!(done(&exports).await["state"], "cancelled");
    assert!(!path.exists());

    ddl(
        &workspace,
        session,
        &child,
        json!({ "action": "dropForeignKey", "name": foreign_key }),
    )
    .await;
    ddl(
        &workspace,
        session,
        &child,
        json!({ "action": "dropColumn", "name": "parent_id" }),
    )
    .await;
    let readonly = workspace::connect(&workspace, config(true), "reader".into())
        .await
        .unwrap();
    assert!(readonly.read_only);
    let denied = catalog::create_database(
        &workspace,
        readonly.session_id,
        new_database(&format!("bee_readonly_{suffix}"), None, None),
        None,
    )
    .await
    .err()
    .unwrap();
    assert!(matches!(
        denied.code,
        crate::issue::IssueCode::ReadOnlyConnection
    ));
    assert!(matches!(
        workspace
            .begin_mutation(readonly.session_id)
            .err()
            .unwrap()
            .code,
        crate::issue::IssueCode::ReadOnlyConnection
    ));
    for sql in [
        format!("UPDATE {} SET description = 'denied'", child.name),
        format!("SELECT 1; DELETE FROM {}", child.name),
    ] {
        let run = workspace::start_query(&workspace, sql, None, None)
            .await
            .unwrap();
        assert_eq!(
            finished(&workspace, run).await["message"]["code"],
            "readOnlyConnection"
        );
    }
    let run = workspace::start_query(
        &workspace,
        format!("SELECT COUNT(*) FROM {}", child.name),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(finished(&workspace, run).await["state"], "complete");
    admin
        .query_drop(format!("DROP TABLE {}, {}", child.name, parent.name))
        .await
        .unwrap();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires a disposable MySQL server; see README"]
async fn rejects_stale_column_and_index_reviews_without_applying_them() {
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let schema = options.db_name().unwrap();
    let mut admin = crate::database::open(options.clone()).await.unwrap();
    let config: ConnectionInput = serde_json::from_value(json!({
        "name": "DDL review fixture", "host": options.ip_or_hostname(), "user": options.user(),
        "password": options.pass(), "port": options.tcp_port(), "database": schema, "tls": false,
    }))
    .unwrap();
    let state = Workspace::default();
    let session = workspace::connect(&state, config, "ddl-review".into())
        .await
        .unwrap()
        .session_id;
    let suffix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let name = format!("bee_ddl_review_{suffix}");
    let table = TableRef {
        schema: schema.to_owned(),
        name: name.clone(),
    };
    admin
        .query_drop(format!(
            "CREATE TABLE {name} (id INT PRIMARY KEY, label VARCHAR(100), KEY label_idx (label))"
        ))
        .await
        .unwrap();
    let column_edit =
        serde_json::from_value(json!({ "action": "dropColumn", "name": "label" })).unwrap();
    let index_edit =
        serde_json::from_value(json!({ "action": "drop", "name": "label_idx" })).unwrap();
    let column_preview = catalog::prepare_schema(&state, session, table.clone(), &column_edit)
        .await
        .unwrap();
    let index_preview = catalog::prepare_index(&state, session, table.clone(), &index_edit)
        .await
        .unwrap();

    admin
        .query_drop(format!(
            "ALTER TABLE {name} MODIFY COLUMN label VARCHAR(120), DROP INDEX label_idx, ADD UNIQUE KEY label_idx (label(10))"
        ))
        .await
        .unwrap();

    let column_apply = catalog::apply_schema(
        &state,
        session,
        table.clone(),
        &column_edit,
        &column_preview,
    )
    .await;
    assert!(matches!(
        column_apply,
        Err(crate::issue::Issue {
            code: crate::issue::IssueCode::ChangeConflict,
            ..
        })
    ));
    let index_apply =
        catalog::apply_index(&state, session, table.clone(), &index_edit, &index_preview).await;
    assert!(matches!(
        index_apply,
        Err(crate::issue::Issue {
            code: crate::issue::IssueCode::IndexChanged,
            ..
        })
    ));
    let structure = serde_json::to_value(
        catalog::table_structure(&state, session, table)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structure["fields"][1]["kind"], "varchar(120)");
    assert!(structure["indexes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|index| {
            index["name"] == "label_idx" && index["unique"] == true && index["prefix"] == 10
        }));
    admin
        .query_drop(format!("DROP TABLE {name}"))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a disposable MySQL server; see README"]
async fn query_cache_evicts_old_results_and_releases_replaced_runs() {
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let config: ConnectionInput = serde_json::from_value(json!({
        "name": "Query cache fixture", "host": options.ip_or_hostname(), "user": options.user(),
        "password": options.pass(), "port": options.tcp_port(), "database": options.db_name(), "tls": false,
    }))
    .unwrap();
    let state = Workspace::default();
    workspace::connect(&state, config, "query-cache".into())
        .await
        .unwrap();

    let mut ids = Vec::new();
    for number in 1..=9 {
        let id = workspace::start_query(&state, format!("SELECT {number} AS n"), None, None)
            .await
            .unwrap();
        assert_eq!(finished(&state, id).await["state"], "complete");
        ids.push(id);
    }
    assert_eq!(state.queries().len(), 8);
    assert!(matches!(
        workspace::query_status(&state, ids[0], 0),
        Err(crate::issue::Issue {
            code: crate::issue::IssueCode::ResultUnavailable,
            ..
        })
    ));

    let replaced = ids[8];
    let latest = workspace::start_query(&state, "SELECT 10 AS n".into(), Some(replaced), None)
        .await
        .unwrap();
    assert_eq!(finished(&state, latest).await["state"], "complete");
    assert!(workspace::query_status(&state, replaced, 0).is_err());
    assert_eq!(state.queries().len(), 8);
    workspace::release_query(&state, ids[3]);
    assert_eq!(state.queries().len(), 7);
    let bytes = workspace::read_page(&state, latest, 0, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!([["10"]])
    );

    workspace::disconnect(&state).await.unwrap();
    assert!(state.queries().is_empty());
}

#[tokio::test]
#[ignore = "requires a disposable SSH forwarding server and MySQL"]
async fn connects_to_mysql_through_openssh() {
    let Some(config) = std::env::var_os("TABLEBEE_TEST_SSH_CONFIG") else {
        return;
    };
    let ssh: Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let input: ConnectionInput = serde_json::from_value(json!({
        "name": "SSH fixture", "host": options.ip_or_hostname(), "user": options.user(),
        "password": options.pass(), "port": options.tcp_port(), "database": options.db_name(), "tls": false,
        "readOnly": true, "ssh": ssh,
    })).unwrap();
    let state = Workspace::default();
    let connection = workspace::connect(&state, input, "ssh".into())
        .await
        .unwrap();
    let outcome = workspace::start_query(&state, "SELECT 123 AS via_ssh".into(), None, None)
        .await
        .unwrap();
    let status = finished(&state, outcome).await;
    assert_eq!(status["state"], "complete", "{status}");
    let rows = workspace::read_page(&state, outcome, 0, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&rows).unwrap(),
        json!([["123"]])
    );
    assert!(connection.ssh.is_some());
    workspace::disconnect(&state).await.unwrap();
    println!("OpenSSH forwarding verified against the disposable MySQL server");
}

#[tokio::test]
async fn opens_sqlite_files_and_streams_cancellable_scripts() {
    use crate::{database::DatabaseEngine, issue::IssueCode};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("warehouse.sqlite");
    let profile = |create, read_only| -> ConnectionInput {
        serde_json::from_value(json!({
            "engine": "sqlite", "name": "Warehouse", "database": path,
            "readOnly": read_only, "createFile": create,
        }))
        .unwrap()
    };
    assert!(workspace::test_connection(profile(true, false))
        .await
        .is_err());
    assert!(!path.exists());
    let state = Workspace::default();
    let open = workspace::connect(&state, profile(true, false), "warehouse".into())
        .await
        .unwrap();
    assert_eq!(open.engine, DatabaseEngine::Sqlite);
    assert_eq!(open.namespace(), "main");
    assert_eq!(open.version, rusqlite::version());
    let session = open.session_id;
    let conflict = workspace::connect(&state, profile(true, false), "collision".into())
        .await
        .err()
        .unwrap();
    assert!(matches!(conflict.code, IssueCode::SqliteFileExists));
    exercise_transfers(&state, session, "main").await;

    let run = workspace::start_query_with_bindings(
        &state,
        "CREATE TABLE parent (id INTEGER PRIMARY KEY);
         CREATE TABLE [order detail] (
            id INTEGER PRIMARY KEY, label TEXT, payload BLOB,
            label_length INT GENERATED ALWAYS AS (length(label)) VIRTUAL,
            FOREIGN KEY (id) REFERENCES parent ON DELETE CASCADE
         );
         CREATE INDEX idx_label ON [order detail](label DESC);
         INSERT INTO parent VALUES (1), (9223372036854775807);
         INSERT INTO [order detail] (id, label, payload) VALUES (1, NULL, NULL),
            (9223372036854775807, :label, x'0001FF');
         CREATE VIEW [order view] AS SELECT id FROM [order detail];
         SELECT id, label, payload FROM [order detail] ORDER BY id;
         WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n < 1800)
            SELECT n FROM seq;"
            .into(),
        None,
        None,
        Some(Bindings::from([(
            "label".into(),
            Some("O'Reilly, hello".into()),
        )])),
    )
    .unwrap();
    let status = finished(&state, run).await;
    assert_eq!(status["state"], "complete", "{status}");
    assert_eq!(status["sets"][6]["rowCount"], 2);
    assert_eq!(status["sets"][7]["rowCount"], 1800);
    let bytes = workspace::read_page(&state, run, 6, 0).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!([
            ["1", null, null],
            ["9223372036854775807", "O'Reilly, hello", "0x0001ff"]
        ])
    );
    let objects = workspace::list_objects(&state, None).await.unwrap();
    assert_eq!(objects.schemas, ["main"]);
    assert!(objects
        .objects
        .iter()
        .any(|entry| entry.name == "order view" && entry.kind == "VIEW"));
    let table = TableRef {
        schema: "main".into(),
        name: "order detail".into(),
    };
    let structure = serde_json::to_value(
        catalog::table_structure(&state, session, table.clone())
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structure["fields"][3]["generated"], true);
    assert_eq!(structure["indexes"][0]["direction"], "DESC");
    assert_eq!(structure["foreignKeys"][0]["referencedColumn"], "id");
    assert!(structure["ddl"]
        .as_str()
        .unwrap()
        .starts_with("CREATE TABLE"));
    assert_eq!(
        workspace::list_columns(&state, table.schema.clone(), table.name.clone())
            .await
            .unwrap()
            .len(),
        4
    );
    let page = || {
        serde_json::from_value(json!({
            "table": table, "columns": ["id", "label"], "page": 0, "perPage": 1,
            "filters": [{ "column": "id", "operator": "ge", "value": "1", "second": "" }],
            "sort": { "column": "id", "direction": "desc" },
        }))
        .unwrap()
    };
    let first =
        serde_json::to_value(catalog::table_page(&state, session, page()).await.unwrap()).unwrap();
    assert_eq!(
        first["rows"],
        json!([["9223372036854775807", "O'Reilly, hello"]])
    );
    assert_eq!(first["hasNext"], true);

    let plan = crate::query_tools::explain(
        &state,
        session,
        "SELECT id FROM [order detail] WHERE label = :label".into(),
        Bindings::from([("label".into(), Some("sample".into()))]),
    )
    .await
    .unwrap();
    assert_eq!(plan["engine"], "sqlite");
    assert!(plan["steps"][0]["detail"]
        .as_str()
        .unwrap()
        .contains("idx_label"));

    let export = CsvExports::default();
    let csv = dir.path().join("table.csv");
    export
        .start(
            state.clone(),
            session,
            ExportSource::Table { request: page() },
            csv.clone(),
        )
        .unwrap();
    let status = done(&export).await;
    assert_eq!(status["state"], "complete", "{status}");
    assert_eq!(status["rows"], 2);
    assert!(std::fs::read_to_string(csv)
        .unwrap()
        .contains("\"9223372036854775807\",\"O'Reilly, hello\""));
    export
        .start(
            state.clone(),
            session,
            ExportSource::Cached { id: run, set: 6 },
            path.clone(),
        )
        .unwrap();
    assert_eq!(done(&export).await["issue"]["code"], "exportUnavailable");
    assert!(workspace::test_connection(profile(false, false))
        .await
        .is_ok());

    let slow = workspace::start_query(&state,
        "SELECT 42; WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq) SELECT sum(n) FROM seq".into(),
        None, None).await.unwrap();
    let published = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if workspace::read_page(&state, slow, 0, 0)
                .await
                .is_ok_and(|page| page == br#"[["42"]]"#)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    workspace::cancel_query(&state, slow).unwrap();
    published.expect("SQLite result was not published while the next statement was still running");
    assert_eq!(finished(&state, slow).await["state"], "cancelled");
    let resume = workspace::start_query(
        &state,
        "SELECT count(*) FROM [order detail]".into(),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(finished(&state, resume).await["state"], "complete");

    let grid = workspace::start_query(
        &state,
        "CREATE TABLE review_grid (id INTEGER PRIMARY KEY, label TEXT);
        INSERT INTO review_grid VALUES (1, 'first'), (2, 'second')"
            .into(),
        None,
        None,
    )
    .await
    .unwrap();
    assert_eq!(finished(&state, grid).await["state"], "complete");
    exercise_grid(
        &state,
        session,
        &TableRef {
            schema: "main".into(),
            name: "review_grid".into(),
        },
    )
    .await;

    let reopen = workspace::activate_profile(&state, "warehouse".into())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reopen.database, open.database);
    workspace::connect(&state, profile(false, true), "viewer".into())
        .await
        .unwrap();
    for sql in [
        "DELETE FROM [order detail]",
        "PRAGMA query_only=0",
        "ATTACH DATABASE ':memory:' AS other",
    ] {
        let run = workspace::start_query(&state, sql.into(), None, None)
            .await
            .unwrap();
        assert_eq!(finished(&state, run).await["state"], "error", "{sql}");
    }
    let valid = workspace::start_query(&state, "SELECT * FROM [order detail]".into(), None, None)
        .await
        .unwrap();
    assert_eq!(finished(&state, valid).await["sets"][0]["rowCount"], 2);
}
