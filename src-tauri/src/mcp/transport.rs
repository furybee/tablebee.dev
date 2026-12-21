use std::sync::Arc;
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
use serde_json::{json, Value};
use tokio::{net::TcpListener, sync::Semaphore};

use super::tools::tools;
use super::{key, Endpoint, Principal, Session, VERSIONS};

const MAX_BODY: usize = 2 * 1024 * 1024;
const SESSION_LIFETIME: Duration = Duration::from_secs(7200);

pub(super) async fn serve(listener: TcpListener, endpoint: Arc<Endpoint>) {
    let limit = Arc::new(Semaphore::new(32));
    let mut stopped = endpoint.stop.clone();
    let mut cleanup = tokio::time::interval(Duration::from_secs(60));
    loop {
        tokio::select! {
            biased;
            _ = stopped.changed() => break,
            _ = cleanup.tick() => {
                endpoint.sessions.lock().unwrap().retain(|_, session| session.touched.elapsed() < SESSION_LIFETIME);
            }
            accepted = listener.accept() => {
                let Ok((socket, _)) = accepted else { break; };
                let Ok(permit) = limit.clone().try_acquire_owned() else { continue; };
                let endpoint = endpoint.clone();
                let mut ended = stopped.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let mut builder = http1::Builder::new();
                    builder.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                    let connection = builder.serve_connection(TokioIo::new(socket), service_fn(move |request| {
                        let endpoint = endpoint.clone();
                        async move { Ok::<_, std::convert::Infallible>(endpoint.http(request).await) }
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

impl Endpoint {
    fn authenticate(&self, headers: &header::HeaderMap) -> Option<Principal> {
        let token = headers
            .get(header::AUTHORIZATION)?
            .as_bytes()
            .strip_prefix(b"Bearer ")?;
        let config = self.config.lock().unwrap();
        config
            .profiles
            .iter()
            .find(|profile| secure_eq(token, profile.token.as_bytes()))
            .map(|profile| profile.principal())
    }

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
        let Some(principal) = self.authenticate(headers) else {
            let mut denied = denied(StatusCode::UNAUTHORIZED);
            denied.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
            return denied;
        };

        let session_id = headers
            .get("Mcp-Session-Id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        if request.method() == Method::DELETE {
            let mut sessions = self.sessions.lock().unwrap();
            let deleted = session_id
                .filter(|id| {
                    sessions
                        .get(id)
                        .is_some_and(|session| session.principal == principal)
                })
                .and_then(|id| sessions.remove(&id))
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
            let config = self.config.lock().unwrap();
            if *self.stop.borrow() {
                return denied(StatusCode::UNAUTHORIZED);
            }
            let Some(profile) = config.profile(&principal) else {
                return denied(StatusCode::UNAUTHORIZED);
            };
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
                    principal,
                    service: self.service(profile.scope.clone()),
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
                        "instructions": "Use list_profiles and activate_profile to connect to an authorized database. This MCP session is separate from the TableBee window. For changes, show the user the review and obtain their approval before apply_review. SQL results stream through query_status and query_page."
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
        let service = {
            let config = self.config.lock().unwrap();
            if !config.contains(&principal) || *self.stop.borrow() {
                return denied(StatusCode::UNAUTHORIZED);
            }
            let mut sessions = self.sessions.lock().unwrap();
            let Some(session) = sessions.get_mut(&session_id) else {
                return denied(StatusCode::NOT_FOUND);
            };
            if session.principal != principal {
                return denied(StatusCode::NOT_FOUND);
            }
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
            session.service.clone()
        };
        let Some(id) = id else {
            return denied(StatusCode::ACCEPTED);
        };
        let message = match method {
            "ping" => rpc_result(id, json!({})),
            "tools/list" => rpc_result(id, json!({ "tools": tools(&service) })),
            "tools/call" => {
                let Some(name) = params["name"].as_str() else {
                    return response(
                        StatusCode::OK,
                        Some(rpc_error(id, -32602, "Missing tool name")),
                    );
                };
                match service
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
        if *self.stop.borrow() || !self.config.lock().unwrap().contains(&principal) {
            return denied(StatusCode::UNAUTHORIZED);
        }
        if service.revoked.load(std::sync::atomic::Ordering::Acquire) {
            return denied(StatusCode::NOT_FOUND);
        }
        response(StatusCode::OK, Some(message))
    }
}
