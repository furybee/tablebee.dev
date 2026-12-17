use serde_json::{json, Value};
use std::time::Duration;

use super::*;
use crate::workspace;
use std::io::Read;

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
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut client = Client {
        port,
        token: key(),
        session: String::new(),
    };
    let (stop, receiver) = watch::channel(false);
    let service = Arc::new(Service {
        info: ServerInfo {
            port,
            url: format!("http://127.0.0.1:{port}/mcp"),
            token: client.token.clone(),
        },
        workspace: Workspace::default(),
        app: None,
        sessions: Mutex::new(HashMap::new()),
        journal: Mutex::new(VecDeque::new()),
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
    assert!(listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["name"] == "prepare_index"));
    let connected = client.call("connect", json!({
        "profileId": "fixture",
        "connection": { "name": "Fixture", "host": options.ip_or_hostname(), "user": options.user(),
            "password": options.pass(), "port": options.tcp_port(), "database": options.db_name(), "tls": false },
    })).await;
    assert_eq!(connected["isError"], false, "{connected}");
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
    let discovered = client.call("list_profiles", json!({})).await;
    assert!(!discovered.to_string().contains(options.pass().unwrap()));
    let journal = client.call("query_journal", json!({})).await;
    assert!(journal["structuredContent"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["source"] == "schemaWrite"));
    client.run("DROP TABLE bee_mcp_index_fixture").await;
    let readonly = client.call("connect", json!({
        "profileId": "fixture-readonly",
        "connection": { "name": "Read-only fixture", "host": options.ip_or_hostname(), "user": options.user(),
            "password": options.pass(), "port": options.tcp_port(), "database": options.db_name(), "tls": false, "readOnly": true },
    })).await;
    assert_eq!(readonly["isError"], false, "{readonly}");
    let prepared = client
        .call(
            "prepare_query",
            json!({
                "sql": "CREATE TABLE bee_mcp_index_fixture (id INT)",
            }),
        )
        .await;
    let applied = client
        .call(
            "apply_review",
            json!({
                "reviewId": prepared["structuredContent"]["reviewId"],
            }),
        )
        .await;
    let id = applied["structuredContent"]["id"].as_u64().unwrap();
    let failed = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status = client.call("query_status", json!({ "id": id })).await;
            if status["structuredContent"]["state"] != "running" {
                break status;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        failed["structuredContent"]["message"]["code"],
        "readOnlyConnection"
    );
    workspace::disconnect(&service.workspace).await.unwrap();
    stop.send(true).unwrap();
    task.await.unwrap();
    assert!(std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}
