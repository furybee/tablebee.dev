use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header,
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use schemars::{schema_for, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{
    net::TcpListener,
    sync::{watch, Mutex as AsyncMutex, Semaphore},
    task::JoinHandle,
};
use uuid::Uuid;

use crate::{
    accounts::{self, Account, AccountEdit},
    catalog::{
        self, IndexEdit, IndexPreview, KeyValue, PageInput, Routine, SchemaEdit, StagedChange,
        TableRef,
    },
    database::{ConnectionInfo, ConnectionInput},
    export::{CsvExports, ExportSource},
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    workspace::{self, Workspace},
};

const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26"];
const MAX_BODY: usize = 2 * 1024 * 1024;
const REVIEW_LIFETIME: Duration = Duration::from_secs(600);
const SESSION_LIFETIME: Duration = Duration::from_secs(7200);

#[derive(Default)]
pub struct McpServer(AsyncMutex<Option<Running>>);

struct Running {
    info: ServerInfo,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

#[derive(Clone, Serialize)]
pub struct ServerInfo {
    port: u16,
    url: String,
    token: String,
}

struct Service {
    workspace: Workspace,
    app: Option<AppHandle>,
    info: ServerInfo,
    sessions: Mutex<HashMap<String, Session>>,
    journal: Mutex<VecDeque<Value>>,
    stop: watch::Receiver<bool>,
}

struct Session {
    protocol: String,
    touched: Instant,
    review: Option<Review>,
}

struct Review {
    id: String,
    target: ConnectionInfo,
    expires: Instant,
    operation: Operation,
}

enum Operation {
    Query {
        sql: String,
        parameters: Option<Bindings>,
    },
    Changes(Vec<StagedChange>),
    Account(Box<AccountEdit>),
    Index {
        table: TableRef,
        edit: IndexEdit,
        preview: IndexPreview,
    },
    Schema {
        table: TableRef,
        edit: SchemaEdit,
        preview: IndexPreview,
    },
}

fn key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn token(app: &AppHandle) -> Result<String, Issue> {
    let path = app
        .path()
        .app_config_dir()
        .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
    std::fs::create_dir_all(&path)?;
    let path = path.join("mcp-token");
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let value = match options.write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            let value = key();
            file.write_all(value.as_bytes())?;
            value
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            std::fs::read_to_string(path)?
        }
        Err(error) => return Err(error.into()),
    };
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(Issue::detail(
            IssueCode::AppError,
            "Invalid TableBee MCP token file",
        ));
    }
    Ok(value)
}

#[tauri::command]
pub async fn mcp_status(server: State<'_, McpServer>) -> Result<Option<ServerInfo>, Issue> {
    Ok(server
        .0
        .lock()
        .await
        .as_ref()
        .map(|running| running.info.clone()))
}

#[tauri::command]
pub async fn mcp_start(
    server: State<'_, McpServer>,
    workspace: State<'_, Workspace>,
    app: AppHandle,
    port: u16,
) -> Result<ServerInfo, Issue> {
    let mut running = server.0.lock().await;
    if let Some(running) = running.as_ref() {
        return Ok(running.info.clone());
    }
    if port == 0 {
        return Err(IssueCode::McpPort.into());
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .map_err(|error| Issue::detail(IssueCode::McpBind, error))?;
    let info = ServerInfo {
        port,
        url: format!("http://127.0.0.1:{port}/mcp"),
        token: token(&app)?,
    };
    let (stop, receiver) = watch::channel(false);
    let service = Arc::new(Service {
        info: info.clone(),
        workspace: workspace.inner().clone(),
        app: Some(app),
        sessions: Mutex::new(HashMap::new()),
        journal: Mutex::new(VecDeque::new()),
        stop: receiver,
    });
    let task = tokio::spawn(serve(listener, service));
    *running = Some(Running {
        info: info.clone(),
        stop,
        task,
    });
    Ok(info)
}

#[tauri::command]
pub async fn mcp_stop(server: State<'_, McpServer>) -> Result<(), Issue> {
    let mut lock = server.0.lock().await;
    if let Some(running) = lock.take() {
        let _ = running.stop.send(true);
        let _ = running.task.await;
    }
    Ok(())
}

async fn serve(listener: TcpListener, service: Arc<Service>) {
    let limit = Arc::new(Semaphore::new(32));
    let mut stopped = service.stop.clone();
    loop {
        tokio::select! {
            biased;
            _ = stopped.changed() => break,
            accepted = listener.accept() => {
                let Ok((socket, _)) = accepted else { break; };
                let Ok(permit) = limit.clone().try_acquire_owned() else { continue; };
                let service = service.clone();
                let mut ended = stopped.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let mut builder = http1::Builder::new();
                    builder.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                    let connection = builder.serve_connection(TokioIo::new(socket), service_fn(move |request| {
                        let service = service.clone();
                        async move { Ok::<_, std::convert::Infallible>(service.http(request).await) }
                    }));
                    tokio::pin!(connection);
                    tokio::select! {
                        _ = &mut connection => {}
                        _ = ended.changed() => {
                            connection.as_mut().graceful_shutdown();
                            let _ = connection.await;
                        }
                    }
                });
            }
        }
    }
}

type HttpResponse = Response<Full<Bytes>>;

fn response(status: StatusCode, body: Option<Value>) -> HttpResponse {
    let response = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store");
    match body {
        Some(value) => response
            .header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(value.to_string())))
            .unwrap(),
        None => response.body(Full::new(Bytes::new())).unwrap(),
    }
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn secure_eq(provided: &[u8], expected: &[u8]) -> bool {
    provided.len() == expected.len()
        && provided
            .iter()
            .zip(expected)
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

impl Service {
    async fn http(self: &Arc<Self>, request: Request<Incoming>) -> HttpResponse {
        let denied = |code| response(code, None);
        if *self.stop.borrow() {
            return denied(StatusCode::SERVICE_UNAVAILABLE);
        }
        if request.uri().path() != "/mcp" {
            return denied(StatusCode::NOT_FOUND);
        }
        let port = self.info.port;
        let addresses = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        let headers = request.headers();
        let host = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok());
        if !addresses
            .iter()
            .any(|address| Some(address.as_str()) == host)
            || headers.get(header::ORIGIN).is_some_and(|origin| {
                !addresses
                    .iter()
                    .any(|address| origin.as_bytes() == format!("http://{address}").as_bytes())
            })
        {
            return denied(StatusCode::FORBIDDEN);
        }
        if !headers
            .get(header::AUTHORIZATION)
            .is_some_and(|authorization| {
                secure_eq(
                    authorization.as_bytes(),
                    format!("Bearer {}", self.info.token).as_bytes(),
                )
            })
        {
            let mut denied = denied(StatusCode::UNAUTHORIZED);
            denied.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
            return denied;
        }

        let session_id = headers
            .get("Mcp-Session-Id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if request.method() == Method::DELETE {
            let deleted = session_id
                .and_then(|id| self.sessions.lock().unwrap().remove(&id))
                .is_some();
            return denied(if deleted {
                StatusCode::NO_CONTENT
            } else {
                StatusCode::NOT_FOUND
            });
        }
        if request.method() != Method::POST {
            let mut denied = denied(StatusCode::METHOD_NOT_ALLOWED);
            denied.headers_mut().insert(
                header::ALLOW,
                header::HeaderValue::from_static("POST, DELETE"),
            );
            return denied;
        }
        if !headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|content| {
                content
                    .split(';')
                    .next()
                    .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
            })
        {
            return denied(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let version = headers.get("MCP-Protocol-Version");
        if version.is_some_and(|version| {
            !VERSIONS
                .iter()
                .any(|item| version.as_bytes() == item.as_bytes())
        }) {
            return denied(StatusCode::BAD_REQUEST);
        }
        let version = version
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = match tokio::time::timeout(
            Duration::from_secs(10),
            Limited::new(request.into_body(), MAX_BODY).collect(),
        )
        .await
        {
            Ok(Ok(body)) => body.to_bytes(),
            Ok(Err(_)) => return denied(StatusCode::PAYLOAD_TOO_LARGE),
            Err(_) => return denied(StatusCode::REQUEST_TIMEOUT),
        };
        let request: Value = match serde_json::from_slice(&body) {
            Ok(value) => value,
            Err(_) => {
                return response(
                    StatusCode::BAD_REQUEST,
                    Some(rpc_error(Value::Null, -32700, "Parse error")),
                )
            }
        };
        if !request.is_object() || request["jsonrpc"] != "2.0" {
            return response(
                StatusCode::BAD_REQUEST,
                Some(rpc_error(Value::Null, -32600, "Invalid request")),
            );
        }
        let id = request.get("id").cloned();
        let method = request.get("method").and_then(Value::as_str);
        if method.is_none()
            && id.is_some()
            && (request.get("result").is_some() || request.get("error").is_some())
        {
            return denied(StatusCode::ACCEPTED);
        }
        let Some(method) = method else {
            return response(
                StatusCode::BAD_REQUEST,
                Some(rpc_error(
                    id.unwrap_or(Value::Null),
                    -32600,
                    "Invalid request",
                )),
            );
        };
        if id
            .as_ref()
            .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
        {
            return response(
                StatusCode::BAD_REQUEST,
                Some(rpc_error(Value::Null, -32600, "Invalid id")),
            );
        }
        let params = &request["params"];
        if method == "initialize" {
            let Some(id) = id else {
                return denied(StatusCode::BAD_REQUEST);
            };
            let Some(requested) = params["protocolVersion"].as_str() else {
                return response(
                    StatusCode::BAD_REQUEST,
                    Some(rpc_error(id, -32602, "Missing protocolVersion")),
                );
            };
            let protocol = VERSIONS
                .iter()
                .copied()
                .find(|version| *version == requested)
                .unwrap_or(VERSIONS[0]);
            let session_id = key();
            let now = Instant::now();
            let mut sessions = self.sessions.lock().unwrap();
            sessions.retain(|_, session| now.duration_since(session.touched) < SESSION_LIFETIME);
            if sessions.len() >= 32 {
                return denied(StatusCode::TOO_MANY_REQUESTS);
            }
            sessions.insert(
                session_id.clone(),
                Session {
                    protocol: protocol.to_owned(),
                    touched: now,
                    review: None,
                },
            );
            let mut result = response(
                StatusCode::OK,
                Some(rpc_result(
                    id,
                    json!({
                        "protocolVersion": protocol,
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "tablebee", "title": "TableBee", "version": env!("CARGO_PKG_VERSION") },
                        "instructions": "Use connection_info to check the active TableBee connection. For changes, show the user the review and obtain their approval before apply_review. SQL runs in the current connection and streams through query_status and query_page."
                    }),
                )),
            );
            result.headers_mut().insert(
                "Mcp-Session-Id",
                header::HeaderValue::from_str(&session_id).unwrap(),
            );
            return result;
        }
        let Some(session_id) = session_id else {
            return denied(StatusCode::BAD_REQUEST);
        };
        {
            let mut sessions = self.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(&session_id) else {
                return denied(StatusCode::NOT_FOUND);
            };
            if session.touched.elapsed() >= SESSION_LIFETIME {
                sessions.remove(&session_id);
                return denied(StatusCode::NOT_FOUND);
            }
            if version
                .as_ref()
                .is_some_and(|version| *version != session.protocol)
            {
                return denied(StatusCode::BAD_REQUEST);
            }
            session.touched = Instant::now();
        }
        let Some(id) = id else {
            return denied(StatusCode::ACCEPTED);
        };
        let message = match method {
            "ping" => rpc_result(id, json!({})),
            "tools/list" => rpc_result(id, json!({ "tools": tools() })),
            "tools/call" => {
                let Some(name) = params["name"].as_str() else {
                    return response(
                        StatusCode::OK,
                        Some(rpc_error(id, -32602, "Missing tool name")),
                    );
                };
                match self
                    .call(
                        &session_id,
                        name,
                        params
                            .get("arguments")
                            .cloned()
                            .unwrap_or_else(|| json!({})),
                    )
                    .await
                {
                    Ok(value) => {
                        let structured = if value.is_object() {
                            value
                        } else {
                            json!({ "value": value })
                        };
                        rpc_result(
                            id,
                            json!({ "content": [{ "type": "text", "text": structured.to_string() }], "structuredContent": structured, "isError": false }),
                        )
                    }
                    Err(error) => rpc_result(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": serde_json::to_string(&error).unwrap_or_default() }],
                            "structuredContent": { "issue": error }, "isError": true
                        }),
                    ),
                }
            }
            _ => rpc_error(id, -32601, "Method not found"),
        };
        response(StatusCode::OK, Some(message))
    }
}

#[derive(Deserialize, JsonSchema)]
struct Empty {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Connect {
    profile_id: String,
    connection: ConnectionInput,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ProfileId {
    profile_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct Schema {
    schema: String,
}

#[derive(Deserialize, JsonSchema)]
struct ListObjects {
    schema: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Table {
    table: TableRef,
}

#[derive(Deserialize, JsonSchema)]
struct RoutineArgs {
    routine: Routine,
}

#[derive(Deserialize, JsonSchema)]
struct TablePageArgs {
    request: PageInput,
}

#[derive(Deserialize, JsonSchema)]
struct Query {
    sql: String,
    parameters: Option<Bindings>,
}

#[derive(Deserialize, JsonSchema)]
struct QueryId {
    id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct QueryStatus {
    id: u64,
    #[serde(default)]
    after_revision: u64,
}

#[derive(Deserialize, JsonSchema)]
struct QueryPage {
    id: u64,
    set: usize,
    page: u64,
}

#[derive(Deserialize, JsonSchema)]
struct QuerySort {
    id: u64,
    set: usize,
    column: Option<usize>,
    #[serde(default)]
    descending: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Changes {
    changes: Vec<StagedChange>,
}

#[derive(Deserialize, JsonSchema)]
struct AccountList {
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: u32,
}

#[derive(Deserialize, JsonSchema)]
struct AccountArgs {
    account: Account,
}

#[derive(Deserialize, JsonSchema)]
struct EditAccount {
    edit: AccountEdit,
}

#[derive(Deserialize, JsonSchema)]
struct EditIndex {
    table: TableRef,
    edit: IndexEdit,
}

#[derive(Deserialize, JsonSchema)]
struct EditSchema {
    table: TableRef,
    edit: SchemaEdit,
}

#[derive(Deserialize, JsonSchema)]
struct TableCell {
    table: TableRef,
    column: String,
    key: Vec<KeyValue>,
}

#[derive(Deserialize, JsonSchema)]
struct TableRow {
    table: TableRef,
    key: Vec<KeyValue>,
}

#[derive(Deserialize, JsonSchema)]
struct CsvRequest {
    source: ExportSource,
}

#[derive(Deserialize, JsonSchema)]
struct CsvId {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ReviewId {
    review_id: String,
}

fn args<T: DeserializeOwned>(input: Value) -> Result<T, Issue> {
    serde_json::from_value(input).map_err(|error| {
        // serde errors can include the supplied value. Tool inputs may contain credentials.
        Issue::detail(
            IssueCode::AppError,
            format!(
                "Invalid tool arguments at line {}, column {}",
                error.line(),
                error.column()
            ),
        )
    })
}

fn result<T: Serialize>(value: T) -> Result<Value, Issue> {
    serde_json::to_value(value).map_err(|error| Issue::detail(IssueCode::AppError, error))
}

macro_rules! define_tools {
    ($($name:ident($input:ty), $read:literal, $description:literal;)+) => {
        fn tools() -> Vec<Value> {
            vec![$(json!({
                "name": stringify!($name), "description": $description,
                "inputSchema": schema_for!($input),
                "annotations": { "readOnlyHint": $read, "openWorldHint": true }
            })),+]
        }

        impl Service {
            async fn call(self: &Arc<Self>, session: &str, name: &str, arguments: Value) -> Result<Value, Issue> {
                match name {
                    $(stringify!($name) => self.$name(session, args::<$input>(arguments)?).await,)+
                    _ => Err(Issue::detail(IssueCode::AppError, "Unknown TableBee tool")),
                }
            }
        }
    };
}

define_tools! {
    connection_info(Empty), true, "Get the current MySQL connection, active database, and environment in the TableBee window.";
    list_profiles(Empty), true, "List connection profiles available during this TableBee session, without credentials.";
    test_connection(Connect), true, "Test a named MySQL connection without switching the window.";
    connect(Connect), false, "Connect the TableBee window to a MySQL server and remember the profile for this app session.";
    activate_profile(ProfileId), false, "Switch the TableBee window to a cached profile by profileId.";
    disconnect(Empty), false, "Disconnect the active MySQL session in the TableBee window.";
    activate_database(Schema), false, "Select a database in the active connection.";
    list_objects(ListObjects), true, "List databases, tables, views and routines. Omit schema to use the active database.";
    list_columns(Table), true, "List column names and types for a table.";
    table_structure(Table), true, "Inspect column definitions, indexes, engine and CREATE TABLE or VIEW SQL.";
    table_page(TablePageArgs), true, "Browse a bounded page of table rows, with optional column selection, filters and sorting. Keys and editable cells are included.";
    routine_definition(RoutineArgs), true, "Get the SQL definition of a procedure or function.";
    prepare_query(Query), true, "Review a SQL statement or script and its destination before running it. For read-only SQL the client can apply the review directly.";
    list_queries(Empty), true, "List query IDs and cached results in the active TableBee connection.";
    query_status(QueryStatus), true, "Poll the state and available row counts of a running or completed query. With afterRevision, null means the status did not change.";
    query_page(QueryPage), true, "Read up to 100 available rows. The result set and page are zero-based.";
    sort_query(QuerySort), false, "Sort a finished result set's local index. Set column to null to restore original order. Indexes are zero-based.";
    cancel_query(QueryId), false, "Interrupt the running query identified by id.";
    release_query(QueryId), false, "Release the local cache for a finished query.";
    query_journal(Empty), true, "Read recent statements recorded through this MCP server for the active connection. Account credentials are masked.";
    prepare_table_changes(Changes), true, "Review grid inserts, updates and deletes before applying them in one transaction. Reuse typed keys from table_page.";
    list_accounts(AccountList), true, "Search and page MySQL users and discover the available direct privileges.";
    account_schemas(Empty), true, "List databases that are visible for account grants.";
    account_detail(AccountArgs), true, "Read a MySQL account's direct global and schema grants, authentication plugin, lock and resource limits.";
    prepare_account(EditAccount), true, "Review creating, renaming, editing or deleting a MySQL account. Passwords are excluded from the review.";
    prepare_index(EditIndex), true, "Validate and review creating, renaming or dropping a secondary index.";
    prepare_schema(EditSchema), true, "Review creating a table or adding, modifying or dropping columns and foreign keys.";
    explain_query(Query), true, "Get the MySQL JSON EXPLAIN plan for a single SELECT without executing it.";
    table_cell(TableCell), true, "Inspect a text or binary value by primary key, with a bounded preview and truncation flag.";
    duplicate_row_values(TableRow), true, "Read insertable values of a row by primary key. Supply a new key and use prepare_table_changes to review the insert.";
    export_csv(CsvRequest), false, "Open TableBee's local save dialog to export a table, SQL query or cached result as CSV.";
    export_status(Empty), true, "Get the current CSV export status and completed row count.";
    cancel_export(CsvId), false, "Cancel an in-progress CSV export.";
    apply_review(ReviewId), false, "Apply the previously reviewed operation on the same connection. For any database change obtain user approval before calling this tool.";
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ConnectionEvent {
    Connected {
        info: ConnectionInfo,
        #[serde(rename = "profileId")]
        profile_id: String,
    },
    Disconnected,
    Database {
        #[serde(rename = "sessionId")]
        session_id: u64,
        schema: String,
    },
}

impl Service {
    fn emit(&self, name: &str, payload: impl Serialize + Clone) {
        if let Some(app) = &self.app {
            let _ = app.emit(name, payload);
        }
    }

    fn journal(&self, session_id: u64, source: &str, statements: Value) {
        {
            let mut journal = self.journal.lock().unwrap();
            for statement in statements.as_array().into_iter().flatten() {
                if journal.len() == 60 {
                    journal.pop_front();
                }
                journal.push_back(
                    json!({ "sessionId": session_id, "source": source, "statement": statement }),
                );
            }
        }
        self.emit(
            "tablebee:mcp-journal",
            json!({ "sessionId": session_id, "source": source, "statements": statements }),
        );
    }

    async fn connection_info(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.current_connection()?)
    }

    async fn list_profiles(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.profiles())
    }

    async fn test_connection(&self, _: &str, input: Connect) -> Result<Value, Issue> {
        result(json!({ "version": workspace::test_connection(input.connection).await? }))
    }

    async fn connect(&self, _: &str, input: Connect) -> Result<Value, Issue> {
        if input.profile_id.trim().is_empty() || input.profile_id.len() > 255 {
            return Err(IssueCode::InvalidConnection.into());
        }
        let info =
            workspace::connect(&self.workspace, input.connection, input.profile_id.clone()).await?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Connected {
                info: info.clone(),
                profile_id: input.profile_id,
            },
        );
        result(info)
    }

    async fn activate_profile(&self, _: &str, input: ProfileId) -> Result<Value, Issue> {
        let info = workspace::activate_profile(&self.workspace, input.profile_id.clone())
            .await?
            .ok_or(IssueCode::NotConnected)?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Connected {
                info: info.clone(),
                profile_id: input.profile_id,
            },
        );
        result(info)
    }

    async fn disconnect(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        workspace::disconnect(&self.workspace).await?;
        self.emit("tablebee:mcp-connection", ConnectionEvent::Disconnected);
        Ok(json!({}))
    }

    async fn activate_database(&self, _: &str, input: Schema) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        workspace::activate_database(&self.workspace, id, input.schema.clone()).await?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Database {
                session_id: id,
                schema: input.schema,
            },
        );
        result(self.workspace.current_connection()?)
    }

    async fn list_objects(&self, _: &str, input: ListObjects) -> Result<Value, Issue> {
        result(workspace::list_objects(&self.workspace, input.schema).await?)
    }

    async fn list_columns(&self, _: &str, input: Table) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(workspace::browser_columns(&self.workspace, id, input.table).await?)
    }

    async fn table_structure(&self, _: &str, input: Table) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::table_structure(&self.workspace, id, input.table).await?)
    }

    async fn table_page(&self, _: &str, input: TablePageArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        let page = result(catalog::table_page(&self.workspace, id, input.request).await?)?;
        self.journal(
            id,
            "tableRead",
            json!([{ "sql": page["sql"], "elapsedMs": page["elapsedMs"], "state": "complete" }]),
        );
        Ok(page)
    }

    async fn routine_definition(&self, _: &str, input: RoutineArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::routine_definition(&self.workspace, id, input.routine).await?)
    }

    fn prepare(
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

    async fn prepare_query(&self, session: &str, input: Query) -> Result<Value, Issue> {
        if input.sql.trim().is_empty() {
            return Err(IssueCode::SqlEmpty.into());
        }
        if input.sql.len() > 1024 * 1024 {
            return Err(IssueCode::SqlTooLong.into());
        }
        let target = workspace::query_target(&self.workspace).await?;
        let preview = json!({ "sql": input.sql, "parameters": input.parameters.as_ref().map(|parameters| parameters.keys().collect::<Vec<_>>()) });
        self.prepare(
            session,
            target,
            Operation::Query {
                sql: input.sql,
                parameters: input.parameters,
            },
            preview,
        )
    }

    async fn query_status(&self, _: &str, input: QueryStatus) -> Result<Value, Issue> {
        result(workspace::query_status(
            &self.workspace,
            input.id,
            input.after_revision,
        )?)
    }

    async fn list_queries(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.queries())
    }

    async fn query_journal(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        let journal = self.journal.lock().unwrap();
        let entries: Vec<_> = journal
            .iter()
            .filter(|entry| entry["sessionId"].as_u64() == Some(id))
            .collect();
        Ok(json!({ "entries": entries }))
    }

    async fn query_page(&self, _: &str, input: QueryPage) -> Result<Value, Issue> {
        let bytes = workspace::read_page(&self.workspace, input.id, input.set, input.page).await?;
        let rows: Value = serde_json::from_slice(&bytes)
            .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
        Ok(json!({ "id": input.id, "set": input.set, "page": input.page, "rows": rows }))
    }

    async fn sort_query(&self, _: &str, input: QuerySort) -> Result<Value, Issue> {
        workspace::sort_query(
            &self.workspace,
            input.id,
            input.set,
            input.column,
            input.descending,
        )
        .await?;
        Ok(json!({}))
    }

    async fn cancel_query(&self, _: &str, input: QueryId) -> Result<Value, Issue> {
        workspace::cancel_query(&self.workspace, input.id)?;
        Ok(json!({}))
    }

    async fn release_query(&self, _: &str, input: QueryId) -> Result<Value, Issue> {
        workspace::release_query(&self.workspace, input.id);
        Ok(json!({}))
    }

    async fn prepare_table_changes(&self, session: &str, input: Changes) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = json!({ "changes": input.changes });
        self.prepare(session, target, Operation::Changes(input.changes), preview)
    }

    async fn list_accounts(&self, _: &str, input: AccountList) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::list_accounts(&self.workspace, id, input.search, input.page).await?)
    }

    async fn account_schemas(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::account_schemas(&self.workspace, id).await?)
    }

    async fn account_detail(&self, _: &str, input: AccountArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::account_detail(&self.workspace, id, input.account).await?)
    }

    async fn prepare_account(&self, session: &str, input: EditAccount) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = input.edit.review();
        self.prepare(
            session,
            target,
            Operation::Account(Box::new(input.edit)),
            preview,
        )
    }

    async fn prepare_index(&self, session: &str, input: EditIndex) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = catalog::prepare_index(
            &self.workspace,
            target.session_id,
            input.table.clone(),
            &input.edit,
        )
        .await?;
        let brief = json!({ "sql": preview.sql, "table": input.table });
        self.prepare(
            session,
            target,
            Operation::Index {
                table: input.table,
                edit: input.edit,
                preview,
            },
            brief,
        )
    }

    async fn prepare_schema(&self, session: &str, input: EditSchema) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = catalog::prepare_schema(
            &self.workspace,
            target.session_id,
            input.table.clone(),
            &input.edit,
        )
        .await?;
        let brief = json!({ "sql": preview.sql, "table": input.table });
        self.prepare(
            session,
            target,
            Operation::Schema {
                table: input.table,
                edit: input.edit,
                preview,
            },
            brief,
        )
    }

    async fn explain_query(&self, _: &str, input: Query) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        query_tools::explain(
            &self.workspace,
            id,
            input.sql,
            input.parameters.unwrap_or_default(),
        )
        .await
    }

    async fn table_cell(&self, _: &str, input: TableCell) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(
            catalog::table_cell(&self.workspace, id, input.table, input.column, input.key).await?,
        )
    }

    async fn duplicate_row_values(&self, _: &str, input: TableRow) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::duplicate_row_values(&self.workspace, id, input.table, input.key).await?)
    }

    async fn export_csv(&self, _: &str, input: CsvRequest) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        let id = self.workspace.current_connection()?.session_id;
        result(
            app.state::<CsvExports>()
                .pick(app, self.workspace.clone(), id, input.source)
                .await?,
        )
    }

    async fn export_status(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        result(app.state::<CsvExports>().status())
    }

    async fn cancel_export(&self, _: &str, input: CsvId) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        app.state::<CsvExports>().cancel(&input.id)?;
        Ok(json!({}))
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
                                schema: target.database,
                            },
                        );
                    }
                }
            }
        });
    }

    async fn apply_review(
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
                if current.session_id != id || current.database != review.target.database {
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
            Operation::Schema {
                table,
                edit,
                preview,
            } => {
                let outcome =
                    catalog::apply_schema(&self.workspace, id, table.clone(), &edit, &preview)
                        .await?;
                self.journal(
                    id,
                    "schemaWrite",
                    json!([{
                        "sql": outcome.sql, "elapsedMs": outcome.elapsed_ms,
                        "state": if outcome.issue.is_some() { "error" } else { "complete" }
                    }]),
                );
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
                self.journal(
                    id,
                    "schemaWrite",
                    json!([{
                        "sql": outcome.sql, "elapsedMs": outcome.elapsed_ms,
                        "state": if outcome.issue.is_some() { "error" } else { "complete" }
                    }]),
                );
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

#[cfg(test)]
mod tests {
    use super::*;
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
            mysql_async::Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap())
                .unwrap();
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
        let table =
            json!({ "schema": options.db_name().unwrap(), "name": "bee_mcp_index_fixture" });
        client.run("CREATE TABLE bee_mcp_index_fixture (id INT PRIMARY KEY, label VARCHAR(100) NOT NULL)").await;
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
}
