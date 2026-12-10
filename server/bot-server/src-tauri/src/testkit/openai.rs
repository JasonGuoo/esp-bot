//! Fixture-driven OpenAI-compatible streaming server on 127.0.0.1.
use super::{Fixture, Script, Seen};
use axum::{body::{Body, Bytes}, extract::State, http::StatusCode, response::{IntoResponse, Response}, routing::post, Json, Router};
use futures_util::stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn stop() -> String { "stop".into() }
fn yes() -> bool { true }

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatResponse {
    /// Normal streamed answer. Delays model first-token latency and pacing.
    Stream {
        chunks: Vec<String>,
        #[serde(default)] reasoning: Vec<String>,
        #[serde(default)] first_token_delay_ms: u64,
        #[serde(default)] chunk_delay_ms: u64,
        #[serde(default = "stop")] finish_reason: String,
        #[serde(default = "yes")] done_marker: bool,
    },
    /// The core's only escalation answer: exactly 〔转交〕.
    Handoff { #[serde(default)] first_token_delay_ms: u64 },
    /// Non-2xx response before any stream.
    HttpError { status: u16, #[serde(default)] body: Value, #[serde(default)] delay_ms: u64 },
    /// Accept the request, send headers, never send a token (timeouts, races, cancellation).
    Hang,
    /// Some tokens, then a clean EOF without finish_reason or [DONE].
    Truncated { chunks: Vec<String>, #[serde(default)] chunk_delay_ms: u64 },
    /// An in-stream provider error event.
    ProviderError { message: String },
}

#[derive(Default)]
pub struct Counters {
    pub requests: AtomicUsize,
    /// Response bodies the client dropped before the end (race losers, interrupts).
    pub cancelled: AtomicUsize,
    pub completed: AtomicUsize,
    pub unmatched: AtomicUsize,
}

struct ChatState { route: String, script: Script, bodies: Mutex<Vec<Value>>, counters: Arc<Counters> }

pub struct FakeChat {
    pub port: u16,
    pub route: String,
    state: Arc<ChatState>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeChat { fn drop(&mut self) { self.task.abort(); } }

struct BodyGuard { counters: Arc<Counters>, finished: bool }
impl Drop for BodyGuard {
    fn drop(&mut self) {
        let slot = if self.finished { &self.counters.completed } else { &self.counters.cancelled };
        slot.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn content_frame(text: &str) -> String { format!("data: {}\n\n", json!({"choices":[{"index":0,"delta":{"content":text}}]})) }
fn reasoning_frame(text: &str) -> String { format!("data: {}\n\n", json!({"choices":[{"index":0,"delta":{"reasoning_content":text}}]})) }

/// (delay before frame, frame) for each response kind; `None` means hang.
pub fn frames(response: &ChatResponse) -> Option<Vec<(u64, String)>> {
    Some(match response {
        ChatResponse::Stream { chunks, reasoning, first_token_delay_ms, chunk_delay_ms, finish_reason, done_marker } => {
            let mut out: Vec<(u64, String)> = reasoning.iter().map(|r| (0, reasoning_frame(r))).collect();
            for (i, c) in chunks.iter().enumerate() {
                out.push((if i == 0 { *first_token_delay_ms } else { *chunk_delay_ms }, content_frame(c)));
            }
            out.push((0, format!("data: {}\n\n", json!({"choices":[{"index":0,"delta":{},"finish_reason":finish_reason}]}))));
            if *done_marker { out.push((0, "data: [DONE]\n\n".into())); }
            out
        }
        ChatResponse::Handoff { first_token_delay_ms } => vec![
            (*first_token_delay_ms, content_frame(crate::brain::fast_core::ESCALATE_MARK)),
            (0, format!("data: {}\n\n", json!({"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}))),
            (0, "data: [DONE]\n\n".into()),
        ],
        ChatResponse::Truncated { chunks, chunk_delay_ms } => chunks.iter().map(|c| (*chunk_delay_ms, content_frame(c))).collect(),
        ChatResponse::ProviderError { message } => vec![(0, format!("data: {}\n\n", json!({"error":{"message":message}})))],
        ChatResponse::Hang => return None,
        ChatResponse::HttpError { .. } => Vec::new(),
    })
}

async fn chat(State(state): State<Arc<ChatState>>, Json(body): Json<Value>) -> Response {
    let index = state.counters.requests.fetch_add(1, Ordering::SeqCst);
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let last_user = messages.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_owned();
    let prompt = messages.iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n");
    state.bodies.lock().unwrap().push(body.clone());
    let picked = state.script.pick::<ChatResponse>(&Seen { last_user: &last_user, prompt: &prompt, index, route: &state.route });
    let Some(response) = picked else {
        state.counters.unmatched.fetch_add(1, Ordering::SeqCst);
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error":{"message":"no fixture rule matched"}}))).into_response();
    };
    if let ChatResponse::HttpError { status, body, delay_ms } = &response {
        tokio::time::sleep(Duration::from_millis(*delay_ms)).await;
        return (StatusCode::from_u16(*status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), Json(body.clone())).into_response();
    }
    let guard = BodyGuard { counters: state.counters.clone(), finished: false };
    let body = match frames(&response) {
        None => Body::from_stream(stream::unfold(guard, |g| async move {
            std::future::pending::<()>().await;
            let _ = &g;
            None::<(Result<Bytes, std::convert::Infallible>, BodyGuard)>
        })),
        Some(frames) => Body::from_stream(stream::unfold((frames.into_iter(), guard), |(mut it, mut g)| async move {
            match it.next() {
                Some((delay, frame)) => {
                    if delay > 0 { tokio::time::sleep(Duration::from_millis(delay)).await; }
                    Some((Ok::<_, std::convert::Infallible>(Bytes::from(frame)), (it, g)))
                }
                None => { g.finished = true; None }
            }
        })),
    };
    Response::builder().status(200).header("content-type", "text/event-stream").header("cache-control", "no-cache").body(body).unwrap()
}

impl FakeChat {
    /// One fake provider endpoint. `route` is matched by `when.route`.
    pub async fn start(fixture: Fixture, route: &str) -> Self {
        assert_eq!(fixture.provider, "openai-chat", "{} is not an openai-chat fixture", fixture.id);
        let state = Arc::new(ChatState { route: route.into(), script: Script::new(fixture), bodies: Mutex::new(Vec::new()), counters: Arc::default() });
        let app = Router::new().route("/chat/completions", post(chat)).route("/v1/chat/completions", post(chat)).with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move { let _ = axum::serve(listener, app).await; });
        Self { port, route: route.into(), state, task }
    }
    pub fn base_url(&self) -> String { format!("http://127.0.0.1:{}", self.port) }
    pub fn counters(&self) -> &Counters { &self.state.counters }
    pub fn requests(&self) -> usize { self.state.counters.requests.load(Ordering::SeqCst) }
    pub fn cancelled(&self) -> usize { self.state.counters.cancelled.load(Ordering::SeqCst) }
    pub fn bodies(&self) -> Vec<Value> { self.state.bodies.lock().unwrap().clone() }
    pub fn answered_by(&self) -> Vec<String> { self.state.script.answered_by() }
    pub fn last_prompt(&self) -> String {
        self.bodies().last().map(|b| b["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default()
    }
    /// Wait until `n` requests arrived (bounded).
    pub async fn wait_requests(&self, n: usize) {
        for _ in 0..500 {
            if self.requests() >= n { return; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("fake {} saw {} of {n} requests", self.route, self.requests());
    }
    pub async fn wait_cancelled(&self, n: usize) {
        for _ in 0..500 {
            if self.cancelled() >= n { return; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("fake {} saw {} of {n} cancelled streams", self.route, self.cancelled());
    }
}
