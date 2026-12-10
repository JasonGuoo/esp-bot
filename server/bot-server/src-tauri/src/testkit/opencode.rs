//! The OpenCode V2 HTTP/SSE subset the harness client uses, scripted by a fixture.
//! The harness runs in `attach` mode against it; the real request ordering,
//! ID checks, delivery binding, route fallback and reply validation all apply.
use super::{Fixture, Script, Seen};
use axum::{body::{Body, Bytes}, extract::{Path, State}, http::{HeaderMap, StatusCode}, response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put}, Json, Router};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;

pub const PASSWORD_ENV: &str = "XIAODAI_E2E_OPENCODE_PASSWORD";
pub const PASSWORD: &str = "offline-e2e-opencode-password-0123456789";

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OpenCodeResponse {
    /// A completed assistant message. `structured` is serialized as the final text
    /// (the device response_schema); `deltas` are streamed first when present.
    Reply {
        #[serde(default)] structured: Option<Value>,
        #[serde(default)] text: Option<String>,
        #[serde(default)] deltas: Vec<String>,
        #[serde(default)] delay_ms: u64,
    },
    /// `session.step.failed` with a native StructuredError (quota, 5xx...).
    StepFailed { error: Value },
    /// `session.execution.failed`.
    ExecutionFailed { error: Value },
    /// Deliver the prompt, start a step, then never finish.
    Hang,
}

#[derive(Default)]
struct Session { model: Value, messages: Vec<Value> }

struct OcState {
    script: Script,
    events: broadcast::Sender<Value>,
    sessions: Mutex<HashMap<String, Session>>,
    prompts: Mutex<Vec<Value>>,
    interrupts: AtomicUsize,
    calls: Mutex<Vec<String>>,
    seq: AtomicUsize,
}

pub struct FakeOpenCode {
    pub port: u16,
    state: Arc<OcState>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for FakeOpenCode { fn drop(&mut self) { self.task.abort(); } }

/// The harness reads its password from an environment variable. Every test uses
/// the same constant value, so setting it once is race-free in practice.
pub fn install_password() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| std::env::set_var(PASSWORD_ENV, PASSWORD));
}

fn authorized(headers: &HeaderMap) -> bool {
    use base64::Engine;
    let expected = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("opencode:{PASSWORD}")));
    headers.get("authorization").and_then(|v| v.to_str().ok()) == Some(expected.as_str())
}

macro_rules! guard { ($state:expr, $headers:expr, $what:expr) => {
    $state.calls.lock().unwrap().push($what);
    if !authorized(&$headers) { return (StatusCode::UNAUTHORIZED, Json(json!({"error":"unauthorized"}))).into_response(); }
} }

fn ok(data: Value) -> Response { Json(json!({ "data": data })).into_response() }

async fn info(State(s): State<Arc<OcState>>, h: HeaderMap) -> Response {
    guard!(s, h, "GET /api/info".into());
    Json(json!({"version":"2.3.0","name":"fake-opencode"})).into_response()
}
async fn mcp(State(s): State<Arc<OcState>>, h: HeaderMap) -> Response {
    guard!(s, h, "GET /api/mcp".into());
    ok(json!([{"name":"browser","status":{"status":"connected"}},{"name":"deepseek-search","status":{"status":"connected"}}]))
}
async fn create(State(s): State<Arc<OcState>>, h: HeaderMap, Json(body): Json<Value>) -> Response {
    guard!(s, h, "POST /api/session".into());
    let id = body["id"].as_str().unwrap_or_default().to_owned();
    s.sessions.lock().unwrap().insert(id.clone(), Session { model: body["model"].clone(), messages: vec![] });
    ok(json!({"id": id}))
}
async fn session_patch(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("PATCH session {id}"));
    ok(json!({"id": id}))
}
async fn session_delete(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("DELETE session {id}"));
    s.sessions.lock().unwrap().remove(&id);
    ok(json!(true))
}
async fn agent(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("POST agent {id}"));
    ok(json!({}))
}
async fn model(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    guard!(s, h, format!("POST model {id}"));
    s.sessions.lock().unwrap().entry(id).or_default().model = body["model"].clone();
    ok(json!({}))
}
async fn put_any(State(s): State<Arc<OcState>>, h: HeaderMap, Path(params): Path<HashMap<String, String>>) -> Response {
    guard!(s, h, format!("PUT {params:?}"));
    ok(json!({}))
}
async fn interrupt(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("POST interrupt {id}"));
    s.interrupts.fetch_add(1, Ordering::SeqCst);
    let _ = s.events.send(json!({"type":"session.execution.interrupted","data":{"sessionID":id}}));
    ok(json!({}))
}
async fn fork(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("POST fork {id}"));
    let fork = format!("ses_fork{}", uuid::Uuid::new_v4().simple());
    let model = s.sessions.lock().unwrap().get(&id).map(|x| x.model.clone()).unwrap_or(Value::Null);
    s.sessions.lock().unwrap().insert(fork.clone(), Session { model, messages: vec![] });
    ok(json!({"id": fork}))
}
async fn messages(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>) -> Response {
    guard!(s, h, format!("GET messages {id}"));
    let list = s.sessions.lock().unwrap().get(&id).map(|x| x.messages.iter().rev().cloned().collect::<Vec<_>>()).unwrap_or_default();
    Json(json!({"data": list, "cursor": {"next": null}})).into_response()
}
async fn message(State(s): State<Arc<OcState>>, h: HeaderMap, Path((id, mid)): Path<(String, String)>) -> Response {
    guard!(s, h, format!("GET message {id}/{mid}"));
    let found = s.sessions.lock().unwrap().get(&id).and_then(|x| x.messages.iter().find(|m| m["id"] == mid.as_str()).cloned());
    match found { Some(m) => ok(m), None => (StatusCode::NOT_FOUND, Json(json!({"error":"no such message"}))).into_response() }
}
async fn event_stream(State(s): State<Arc<OcState>>, h: HeaderMap) -> Response {
    guard!(s, h, "GET /api/event".into());
    let rx = s.events.subscribe();
    let first = futures_util::stream::once(async { Ok::<_, std::convert::Infallible>(Bytes::from(format!("data: {}\n\n", json!({"type":"server.connected","data":{}})))) });
    let rest = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(event) => return Some((Ok(Bytes::from(format!("data: {event}\n\n"))), rx)),
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return None,
            }
        }
    });
    Response::builder().status(200).header("content-type", "text/event-stream").body(Body::from_stream(first.chain(rest))).unwrap()
}
async fn prompt(State(s): State<Arc<OcState>>, h: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    guard!(s, h, format!("POST prompt {id}"));
    let input = body["id"].as_str().unwrap_or_default().to_owned();
    let text = body["text"].as_str().unwrap_or_default().to_owned();
    let index = { let mut p = s.prompts.lock().unwrap(); p.push(body.clone()); p.len() - 1 };
    let model = {
        let mut sessions = s.sessions.lock().unwrap();
        let session = sessions.entry(id.clone()).or_default();
        session.messages.push(json!({"id": input, "type": "user", "sessionID": id}));
        session.model.clone()
    };
    let response = s.script.pick::<OpenCodeResponse>(&Seen { last_user: &text, prompt: &text, index, route: "" })
        .unwrap_or(OpenCodeResponse::ExecutionFailed { error: json!({"message":"no fixture rule matched"}) });
    let state = s.clone();
    let session = id.clone();
    let inbox = input.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let send = |kind: &str, data: Value| { let mut data = data; data["sessionID"] = json!(session); let _ = state.events.send(json!({"type":kind,"data":data})); };
        send("session.inbox.delivered", json!({"inboxID": inbox}));
        let assistant = format!("msg_{}", state.seq.fetch_add(1, Ordering::SeqCst) + 1_000_000);
        let model_ref = json!({"providerID": model["providerID"], "id": model["id"]});
        send("session.step.started", json!({"assistantMessageID": assistant, "model": model_ref}));
        match response {
            OpenCodeResponse::Reply { structured, text, deltas, delay_ms } => {
                let full = structured.map(|v| v.to_string()).or(text).unwrap_or_else(|| deltas.concat());
                for d in &deltas {
                    if delay_ms > 0 { tokio::time::sleep(Duration::from_millis(delay_ms)).await; }
                    send("session.text.delta", json!({"assistantMessageID": assistant, "delta": d}));
                }
                send("session.text.ended", json!({"assistantMessageID": assistant, "text": full}));
                state.sessions.lock().unwrap().entry(session.clone()).or_default().messages.push(json!({
                    "id": assistant, "type": "assistant", "model": model_ref, "content": [{"type":"text","text": full}]
                }));
                send("session.step.ended", json!({"assistantMessageID": assistant}));
                send("session.execution.succeeded", json!({}));
            }
            OpenCodeResponse::StepFailed { error } => send("session.step.failed", json!({"assistantMessageID": assistant, "error": error})),
            OpenCodeResponse::ExecutionFailed { error } => send("session.execution.failed", json!({"error": error})),
            OpenCodeResponse::Hang => {}
        }
    });
    ok(json!({"id": input, "sessionID": id, "type": "user"}))
}

impl FakeOpenCode {
    pub async fn start(fixture: Fixture) -> Self {
        assert_eq!(fixture.provider, "opencode", "{} is not an opencode fixture", fixture.id);
        install_password();
        let (events, _) = broadcast::channel(256);
        let state = Arc::new(OcState { script: Script::new(fixture), events, sessions: Mutex::default(), prompts: Mutex::default(),
            interrupts: AtomicUsize::new(0), calls: Mutex::default(), seq: AtomicUsize::new(0) });
        let app = Router::new()
            .route("/api/info", get(info))
            .route("/api/mcp", get(mcp))
            .route("/api/event", get(event_stream))
            .route("/api/session", post(create))
            .route("/api/session/{id}", patch(session_patch).delete(session_delete))
            .route("/api/session/{id}/agent", post(agent))
            .route("/api/session/{id}/model", post(model))
            .route("/api/session/{id}/environment", put(|s: State<Arc<OcState>>, h: HeaderMap| async move { guard!(s, h, "PUT environment".into()); ok(json!({})) }))
            .route("/api/experimental/session/{id}/instructions/entries/{entry}", put(put_any))
            .route("/api/session/{id}/interrupt", post(interrupt))
            .route("/api/session/{id}/fork", post(fork))
            .route("/api/session/{id}/prompt", post(prompt))
            .route("/api/session/{id}/message", get(messages))
            .route("/api/session/{id}/message/{mid}", get(message))
            .route("/api/session/{id}/form/{form}", delete(|s: State<Arc<OcState>>, h: HeaderMap| async move { guard!(s, h, "DELETE form".into()); ok(json!({})) }))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        Self { port, state, task }
    }
    pub fn base_url(&self) -> String { format!("http://127.0.0.1:{}", self.port) }
    /// Point a harness config at this fake (attach mode, loopback only).
    pub fn configure(&self, harness: &mut crate::harness::HarnessConfig) {
        harness.mode = "attach".into();
        harness.base_url = self.base_url();
        harness.password_env = PASSWORD_ENV.into();
        harness.request_timeout_ms = 3_000;
        harness.stream_idle_timeout_ms = 5_000;
        harness.turn_timeout_ms = 20_000;
    }
    pub fn prompts(&self) -> Vec<Value> { self.state.prompts.lock().unwrap().clone() }
    pub fn interrupts(&self) -> usize { self.state.interrupts.load(Ordering::SeqCst) }
    pub fn calls(&self) -> Vec<String> { self.state.calls.lock().unwrap().clone() }
    pub fn answered_by(&self) -> Vec<String> { self.state.script.answered_by() }
}
