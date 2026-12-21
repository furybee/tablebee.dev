use serde_json::{json, Value};
use std::time::Duration;

use super::*;
use crate::workspace;
use std::io::{Read, Write};

struct Client {
    port: u16,
    token: String,
    session: String,
}

impl Client {
    async fn post(
        &self,
        message: Value,
        token: bool,
        origin: Option<&str>,
    ) -> (u16, String, Value) {
        let authority = format!("127.0.0.1:{}", self.port);
        let session = self.session.clone();
        let authorization = if token {
            format!("Authorization: Bearer {}\r\n", self.token)
        } else {
            String::new()
        };
        let origin = origin.map_or_else(String::new, |value| format!("Origin: {value}\r\n"));
        let body = message.to_string();
        tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(&authority).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(12))).unwrap();
            let session = if session.is_empty() { String::new() } else { format!("Mcp-Session-Id: {session}\r\n") };
            write!(stream, "POST /mcp HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n{authorization}{origin}{session}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            let mut raw = String::new();
            stream.read_to_string(&mut raw).unwrap();
            let (head, body) = raw.split_once("\r\n\r\n").unwrap();
            let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
            let json = if body.is_empty() { Value::Null } else { serde_json::from_str(body).unwrap() };
            (status, head.to_owned(), json)
        }).await.unwrap()
    }

    async fn call(&self, name: &str, arguments: Value) -> Value {
        let (status, _, reply) = self.post(json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments },
        }), true, None).await;
        assert_eq!(status, 200);
        reply["result"].clone()
    }

    async fn run(&self, sql: &str) -> u64 {
        let prepared = self.call("prepare_query", json!({ "sql": sql })).await;
        assert_eq!(prepared["isError"], false, "{prepared}");
        let applied = self
            .call(
                "apply_review",
                json!({
                    "reviewId": prepared["structuredContent"]["reviewId"],
                }),
            )
            .await;
        assert_eq!(applied["isError"], false, "{applied}");
        let id = applied["structuredContent"]["id"].as_u64().unwrap();
        for _ in 0..100 {
            let status = self.call("query_status", json!({ "id": id })).await;
            let state = status["structuredContent"]["state"].as_str().unwrap();
            if state != "running" {
                assert_eq!(state, "complete", "{status}");
                return id;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("SQL query did not finish")
    }
}

#[tokio::test]
#[ignore = "requires a disposable MySQL server and a loopback listener"]
async fn http_tools_connect_review_stream_and_manage_schema() {
    let options =
        mysql_async::Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
    let desktop = Workspace::default();
    let mut config = Config::default();
    let mut grants = Vec::new();
    for (id, name, read_only) in [
        ("fixture", "Fixture", false),
        ("fixture-readonly", "Read-only fixture", true),
    ] {
        let connection = json!({
            "name": name, "host": options.ip_or_hostname(), "user": options.user(),
            "password": options.pass(), "port": options.tcp_port(), "database": options.db_name(),
            "tls": false,
        });
        workspace::connect(
            &desktop,
            serde_json::from_value(connection.clone()).unwrap(),
            id.into(),
        )
        .await
        .unwrap();
        grants.push(json!({ "id": id, "connection": connection, "readOnly": read_only }));
    }
    config
        .save(
            serde_json::from_value(json!({
                "name": "Test assistant", "connections": grants,
            }))
            .unwrap(),
        )
        .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut client = Client {
        port,
        token: config.profiles[0].token.clone(),
        session: String::new(),
    };
    let (stop, receiver) = watch::channel(false);
    let service = Arc::new(Endpoint {
        info: ServerInfo {
            port,
            url: format!("http://127.0.0.1:{port}/mcp"),
        },
        config: Arc::new(Mutex::new(config)),
        desktop,
        app: None,
        sessions: Mutex::new(HashMap::new()),
        stop: receiver,
    });
    let task = tokio::spawn(serve(listener, service.clone()));
    let initialize = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": VERSIONS[0], "capabilities": {}, "clientInfo": { "name": "tablebee-test", "version": "1" },
    }});
    assert_eq!(client.post(initialize.clone(), false, None).await.0, 401);
    assert_eq!(
        client
            .post(initialize.clone(), true, Some("https://test.invalid"))
            .await
            .0,
        403
    );
    let (status, headers, reply) = client.post(initialize, true, None).await;
    assert_eq!(status, 200);
    assert_eq!(reply["result"]["protocolVersion"], VERSIONS[0]);
    client.session = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("Mcp-Session-Id")
                .then(|| value.trim().to_owned())
        })
        .unwrap();
    assert_eq!(
        client
            .post(
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                true,
                None
            )
            .await
            .0,
        202
    );
    let listed = client
        .post(
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
            true,
            None,
        )
        .await
        .2;
    let tools = listed["result"]["tools"].as_array().unwrap();
    for name in [
        "prepare_index",
        "database_options",
        "prepare_database",
        "copy_rows",
        "preview_csv_import",
        "prepare_csv_import",
        "export_sql",
        "export_json",
        "prepare_table_action",
        "dump_database",
    ] {
        assert!(tools.iter().any(|tool| tool["name"] == name), "{name}");
    }
    let connected = client
        .call("activate_profile", json!({ "profileId": "fixture" }))
        .await;
    assert_eq!(connected["isError"], false, "{connected}");
    let creation_options = client.call("database_options", json!({})).await;
    assert!(creation_options["structuredContent"]["encodings"]
        .as_array()
        .unwrap()
        .contains(&json!("utf8mb4")));
    let database = format!("tablebee_mcp_db_{}", uuid::Uuid::new_v4().simple());
    let prepared = client
        .call(
            "prepare_database",
            json!({
                "name": database, "encoding": "utf8mb4", "collation": "utf8mb4_bin"
            }),
        )
        .await;
    assert_eq!(prepared["isError"], false, "{prepared}");
    let preview = &prepared["structuredContent"]["preview"]["sql"];
    assert_eq!(
        preview,
        &json!(format!(
            "CREATE DATABASE `{database}` CHARACTER SET `utf8mb4` COLLATE `utf8mb4_bin`"
        ))
    );
    let before = client.call("list_objects", json!({})).await;
    assert!(!before["structuredContent"]["schemas"]
        .as_array()
        .unwrap()
        .contains(&json!(database)));
    let review = prepared["structuredContent"]["reviewId"].clone();
    let applied = client
        .call("apply_review", json!({ "reviewId": review }))
        .await;
    assert_eq!(applied["isError"], false, "{applied}");
    assert!(applied["structuredContent"]["issue"].is_null(), "{applied}");
    assert_eq!(&applied["structuredContent"]["sql"], preview);
    let after = client.call("list_objects", json!({})).await;
    assert!(after["structuredContent"]["schemas"]
        .as_array()
        .unwrap()
        .contains(&json!(database)));
    let journal = client.call("query_journal", json!({})).await;
    assert!(journal["structuredContent"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| {
            entry["source"] == "schemaWrite"
                && &entry["statement"]["sql"] == preview
                && entry["statement"]["state"] == "complete"
        }));
    let replayed = client
        .call("apply_review", json!({ "reviewId": review }))
        .await;
    assert_eq!(replayed["structuredContent"]["issue"]["code"], "mcpReview");
    client.run(&format!("USE `{database}`")).await;
    let current = client.call("connection_info", json!({})).await;
    assert_eq!(current["structuredContent"]["database"], database);
    let default_database = options.db_name().unwrap().replace('`', "``");
    client
        .run(&format!(
            "USE `{default_database}`; DROP DATABASE `{database}`"
        ))
        .await;
    let table = json!({ "schema": options.db_name().unwrap(), "name": "bee_mcp_index_fixture" });
    client
        .run("CREATE TABLE bee_mcp_index_fixture (id INT PRIMARY KEY, label VARCHAR(100) NOT NULL)")
        .await;
    let prepared = client.call("prepare_index", json!({
        "table": table, "edit": { "action": "create", "name": "idx_label", "kind": "index", "parts": [
            { "column": "label", "prefix": 12, "direction": "desc" }, { "column": "id", "direction": "asc" },
        ]},
    })).await;
    let review = prepared["structuredContent"]["reviewId"].clone();
    assert!(prepared["structuredContent"]["preview"]["sql"]
        .as_str()
        .unwrap()
        .contains("`label`(12) DESC, `id` ASC"));
    let (_, headers, _) = client
        .post(
            json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {
                "protocolVersion": VERSIONS[0], "capabilities": {},
                "clientInfo": { "name": "tablebee-second-test", "version": "1" },
            }}),
            true,
            None,
        )
        .await;
    let other_client = Client {
        port,
        token: client.token.clone(),
        session: headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("Mcp-Session-Id")
                    .then(|| value.trim().to_owned())
            })
            .unwrap(),
    };
    assert_ne!(other_client.session, client.session);
    assert_eq!(
        other_client
            .call("apply_review", json!({ "reviewId": review }))
            .await["isError"],
        true
    );
    let applied = client
        .call("apply_review", json!({ "reviewId": review }))
        .await;
    assert!(applied["structuredContent"]["issue"].is_null(), "{applied}");
    assert_eq!(
        client
            .call("apply_review", json!({ "reviewId": review }))
            .await["isError"],
        true
    );
    let structure = client
        .call("table_structure", json!({ "table": table }))
        .await;
    assert!(structure["structuredContent"]["indexes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|index| index["name"] == "idx_label"
            && index["prefix"] == 12
            && index["direction"] == "D"));
    for edit in [
        json!({ "action": "rename", "name": "idx_label", "target": "idx_renamed" }),
        json!({ "action": "drop", "name": "idx_renamed" }),
    ] {
        let prepared = client
            .call("prepare_index", json!({ "table": table, "edit": edit }))
            .await;
        let done = client
            .call(
                "apply_review",
                json!({ "reviewId": prepared["structuredContent"]["reviewId"] }),
            )
            .await;
        assert_eq!(done["isError"], false, "{done}");
        assert!(done["structuredContent"]["issue"].is_null(), "{done}");
    }
    let query = client.run("INSERT INTO bee_mcp_index_fixture VALUES (1, 'sample'); SELECT * FROM bee_mcp_index_fixture").await;
    let page = client
        .call("query_page", json!({ "id": query, "set": 1, "page": 0 }))
        .await;
    assert_eq!(page["structuredContent"]["rows"], json!([["1", "sample"]]));
    let explain = client
        .call(
            "explain_query",
            json!({
                "sql": "SELECT label FROM bee_mcp_index_fixture WHERE id = :id",
                "parameters": { "id": "1" },
            }),
        )
        .await;
    assert_eq!(
        explain["structuredContent"]["query_block"]["table"]["key"],
        "PRIMARY"
    );
    let prepared = client.call("prepare_schema", json!({
        "table": table, "edit": { "action": "addColumn", "column": {
            "name": "note", "dataType": "TEXT", "nullable": true, "default": { "kind": "none" },
        }},
    })).await;
    assert_eq!(prepared["isError"], false, "{prepared}");
    let done = client
        .call(
            "apply_review",
            json!({
                "reviewId": prepared["structuredContent"]["reviewId"],
            }),
        )
        .await;
    assert_eq!(done["isError"], false, "{done}");
    assert!(done["structuredContent"]["issue"].is_null(), "{done}");
    let values = client
        .call(
            "duplicate_row_values",
            json!({
                "table": table, "key": [{ "type": "int", "value": "1" }],
            }),
        )
        .await;
    assert_eq!(
        values["structuredContent"],
        json!({ "label": "sample", "note": null })
    );
    let copied = client
        .call(
            "copy_rows",
            json!({
                "table": table, "keys": [[{"type":"int","value":"1"}]], "format": "json"
            }),
        )
        .await;
    assert_eq!(copied["isError"], false, "{copied}");
    let copied: Value =
        serde_json::from_str(copied["structuredContent"]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        copied,
        json!([{ "id": "1", "label": "sample", "note": null }])
    );
    let input = json!({ "table": table, "separator": "comma", "csv": "id,label\n44,Imported\n" });
    let preview = client.call("preview_csv_import", input.clone()).await;
    assert_eq!(preview["structuredContent"]["rowCount"], 1);
    assert_eq!(preview["structuredContent"]["rejected"], json!([]));
    let reviewed = client.call("prepare_csv_import", input).await;
    assert_eq!(reviewed["isError"], false, "{reviewed}");
    let imported = client
        .call(
            "apply_review",
            json!({ "reviewId": reviewed["structuredContent"]["reviewId"] }),
        )
        .await;
    assert_eq!(imported["isError"], false, "{imported}");
    let copied = client
        .call(
            "copy_rows",
            json!({
                "table": table, "keys": [[{"type":"int","value":"44"}]], "format": "csv"
            }),
        )
        .await;
    assert!(copied["structuredContent"]["text"]
        .as_str()
        .unwrap()
        .contains("\"Imported\""));
    let discovered = client.call("list_profiles", json!({})).await;
    assert!(!discovered.to_string().contains(options.pass().unwrap()));
    let journal = client.call("query_journal", json!({})).await;
    assert!(journal["structuredContent"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["source"] == "schemaWrite"));
    let drop = client
        .call(
            "prepare_table_action",
            json!({
                "table": table, "edit": { "action": "drop" },
            }),
        )
        .await;
    assert_eq!(drop["isError"], false, "{drop}");
    assert!(drop["structuredContent"]["preview"]["sql"]
        .as_str()
        .unwrap()
        .starts_with("DROP TABLE"));
    let applied = client
        .call(
            "apply_review",
            json!({ "reviewId": drop["structuredContent"]["reviewId"] }),
        )
        .await;
    assert_eq!(applied["isError"], false, "{applied}");
    assert!(applied["structuredContent"]["issue"].is_null(), "{applied}");
    let readonly = client
        .call(
            "activate_profile",
            json!({ "profileId": "fixture-readonly" }),
        )
        .await;
    assert_eq!(readonly["isError"], false, "{readonly}");
    assert_eq!(readonly["structuredContent"]["readOnly"], true);
    let denied = client
        .call("prepare_database", json!({ "name": database }))
        .await;
    assert_eq!(
        denied["structuredContent"]["issue"]["code"],
        "mcpProfileDenied"
    );
    let prepared = client
        .call(
            "prepare_query",
            json!({
                "sql": "CREATE TABLE bee_mcp_index_fixture (id INT)",
            }),
        )
        .await;
    assert_eq!(
        prepared["structuredContent"]["issue"]["code"],
        "readOnlyConnection"
    );
    client.run("SELECT 1").await;
    workspace::disconnect(&service.desktop).await.unwrap();
    stop.send(true).unwrap();
    task.await.unwrap();
    assert!(std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}

#[tokio::test]
async fn scoped_profiles_keep_connections_queries_and_tokens_separate() {
    use profiles::ProfileAction;

    async fn initialize(client: &mut Client) {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": VERSIONS[0], "capabilities": {}, "clientInfo": { "name": "tablebee-test", "version": "1" },
        }});
        let (status, headers, _) = client.post(request, true, None).await;
        assert_eq!(status, 200);
        client.session = headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("Mcp-Session-Id")
                    .then(|| value.trim().into())
            })
            .unwrap();
    }

    let directory = tempfile::tempdir().unwrap();
    let fixture = |name| {
        let path = directory.path().join(format!("{name}.sqlite"));
        let database = rusqlite::Connection::open(&path).unwrap();
        database.execute_batch("CREATE TABLE inventory (id INTEGER PRIMARY KEY); INSERT INTO inventory VALUES (1);").unwrap();
        json!({ "engine": "sqlite", "database": path, "name": name })
    };
    let desktop = Workspace::default();
    let private = fixture("Private");
    let read = fixture("Reporting");
    let write = fixture("Sandbox");
    workspace::connect(
        &desktop,
        serde_json::from_value(private).unwrap(),
        "private".into(),
    )
    .await
    .unwrap();
    let mut config = Config::default();
    for (name, connections) in [
        (
            "Codex",
            json!([
                { "id": "reporting", "connection": read },
                { "id": "sandbox", "connection": write, "readOnly": false }
            ]),
        ),
        ("Other", json!([{ "id": "sandbox", "connection": write }])),
    ] {
        config
            .save(
                serde_json::from_value(json!({ "name": name, "connections": connections }))
                    .unwrap(),
            )
            .unwrap();
    }
    let obsolete_token = key();
    std::fs::write(directory.path().join("mcp-token"), &obsolete_token).unwrap();
    let mut old_config = serde_json::to_value(&config).unwrap();
    old_config["legacy"] = json!(true);
    std::fs::write(
        directory.path().join("mcp-profiles.json"),
        serde_json::to_vec(&old_config).unwrap(),
    )
    .unwrap();
    let config = Config::read(directory.path()).unwrap();
    let primary = config.profiles[0].clone();
    let secondary = config.profiles[1].clone();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, receiver) = watch::channel(false);
    let endpoint = Arc::new(Endpoint {
        info: ServerInfo {
            port,
            url: format!("http://127.0.0.1:{port}/mcp"),
        },
        desktop: desktop.clone(),
        config: Arc::new(Mutex::new(config)),
        app: None,
        sessions: Mutex::new(HashMap::new()),
        stop: receiver,
    });
    let server = tokio::spawn(serve(listener, endpoint.clone()));
    let mut first = Client {
        port,
        token: primary.token.clone(),
        session: String::new(),
    };
    let mut second = Client {
        port,
        token: secondary.token.clone(),
        session: String::new(),
    };
    initialize(&mut first).await;
    initialize(&mut second).await;
    let ping = json!({ "jsonrpc": "2.0", "method": "ping", "id": 3 });
    let wrong = Client {
        port,
        token: secondary.token,
        session: first.session.clone(),
    };
    assert_eq!(wrong.post(ping.clone(), true, None).await.0, 404);
    let legacy = Client {
        port,
        token: obsolete_token,
        session: first.session.clone(),
    };
    assert_eq!(legacy.post(ping.clone(), true, None).await.0, 401);

    let profiles = first.call("list_profiles", json!({})).await;
    assert_eq!(profiles["structuredContent"]["reporting"]["readOnly"], true);
    assert_eq!(profiles["structuredContent"]["sandbox"]["readOnly"], false);
    assert!(profiles["structuredContent"]["private"].is_null());
    let reply = first
        .call("activate_profile", json!({ "profileId": "private" }))
        .await;
    assert_eq!(
        reply["structuredContent"]["issue"]["code"], "mcpProfileDenied",
        "{reply}"
    );
    for name in [
        "connect",
        "test_connection",
        "list_table_views",
        "save_table_view",
        "delete_table_view",
    ] {
        let reply = first.call(name, json!({})).await;
        assert_eq!(
            reply["structuredContent"]["issue"]["code"], "appError",
            "{reply}"
        );
    }
    let report = first
        .call("activate_profile", json!({ "profileId": "reporting" }))
        .await;
    assert_eq!(report["structuredContent"]["readOnly"], true);
    assert_eq!(desktop.current_connection().unwrap().name, "Private");
    assert_eq!(
        second.call("connection_info", json!({})).await["structuredContent"]["issue"]["code"],
        "notConnected"
    );

    let tools = second
        .post(
            json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }),
            true,
            None,
        )
        .await
        .2;
    let tools = tools["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "prepare_query"));
    for denied in [
        "connect",
        "test_connection",
        "prepare_table_changes",
        "prepare_table_action",
    ] {
        assert!(!tools.iter().any(|tool| tool["name"] == denied));
    }
    let write_review = first
        .call(
            "prepare_query",
            json!({ "sql": "INSERT INTO inventory VALUES (2)" }),
        )
        .await;
    assert_eq!(
        write_review["structuredContent"]["issue"]["code"],
        "readOnlyConnection"
    );
    let write_tool = first.call("prepare_table_action", json!({ "table": { "schema": "main", "name": "inventory" }, "edit": { "action": "drop" } })).await;
    assert_eq!(
        write_tool["structuredContent"]["issue"]["code"],
        "mcpProfileDenied"
    );

    let query = first.run("SELECT id FROM inventory").await;
    let page = first
        .call("query_page", json!({ "id": query, "set": 0, "page": 0 }))
        .await;
    assert_eq!(page["structuredContent"]["rows"], json!([["1"]]));
    let page = second
        .call("query_page", json!({ "id": query, "set": 0, "page": 0 }))
        .await;
    assert_eq!(
        page["structuredContent"]["issue"]["code"],
        "resultUnavailable"
    );
    assert!(desktop.queries().is_empty());

    let sandbox = first
        .call("activate_profile", json!({ "profileId": "sandbox" }))
        .await;
    assert_eq!(sandbox["structuredContent"]["readOnly"], false);
    first.run("INSERT INTO inventory VALUES (2)").await;
    let report = first
        .call("activate_profile", json!({ "profileId": "reporting" }))
        .await;
    assert_eq!(report["structuredContent"]["readOnly"], true);
    let query = first.run("SELECT id FROM inventory ORDER BY id").await;
    let page = first
        .call("query_page", json!({ "id": query, "set": 0, "page": 0 }))
        .await;
    assert_eq!(page["structuredContent"]["rows"], json!([["1"]]));

    let renewed_token = {
        let mut config = endpoint.config.lock().unwrap();
        config
            .apply_action(&primary.id, ProfileAction::Rotate)
            .unwrap();
        endpoint.invalidate(&config);
        config.profiles[0].token.clone()
    };
    assert_eq!(first.post(ping.clone(), true, None).await.0, 401);
    first.token = renewed_token;
    assert_eq!(first.post(ping.clone(), true, None).await.0, 404);
    assert_eq!(second.post(ping.clone(), true, None).await.0, 200);
    initialize(&mut first).await;
    assert_eq!(first.post(ping.clone(), true, None).await.0, 200);
    {
        let mut config = endpoint.config.lock().unwrap();
        config
            .apply_action(&primary.id, ProfileAction::Delete)
            .unwrap();
        endpoint.invalidate(&config);
    }
    assert_eq!(first.post(ping, true, None).await.0, 401);
    stop.send(true).unwrap();
    server.await.unwrap();
}
