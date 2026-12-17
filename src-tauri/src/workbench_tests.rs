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
