//! Replays the shared mock-LLM fixture `tests/fixtures/llm/route_race.json` against the core
//! directly (no brain): one loopback SSE server per fixture route, then race/failover checks.
//! Keeps the fixture's route semantics and the core's policy in lock-step.
use fast_responder::{CancellationToken, Config, Core, EngineMode, Event, Route};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn fixture() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/llm/route_race.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(fixture["format"], "xiaodai-llm-fixture/1");
    fixture
}

fn response_for(route: &str) -> Value {
    fixture()["rules"].as_array().unwrap().iter()
        .find(|r| r["when"]["route"] == route).unwrap_or_else(|| panic!("no fixture rule for route {route}"))["response"].clone()
}

#[derive(Default)]
struct Stats { requests: AtomicUsize, gone: AtomicUsize }

async fn serve(route: &str) -> (Route, Arc<Stats>) {
    let response = response_for(route);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let stats = Arc::new(Stats::default());
    let st = stats.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let response = response.clone();
            let st = st.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let end = loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 { return; }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") { break p + 4; }
                };
                let head = String::from_utf8_lossy(&buf[..end]).to_lowercase();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                while buf.len() < end + len {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 { return; }
                    buf.extend_from_slice(&tmp[..n]);
                }
                st.requests.fetch_add(1, Ordering::SeqCst);
                let delta = |s: &str| format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{"content":s}}]}));
                let chunks = |r: &Value| r["chunks"].as_array().map(|c| c.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default();
                let ok = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                let mut body: Vec<String> = Vec::new();
                match response["kind"].as_str().unwrap() {
                    "stream" => {
                        tokio::time::sleep(Duration::from_millis(response["first_token_delay_ms"].as_u64().unwrap_or(0))).await;
                        body.push(ok.into());
                        body.extend(chunks(&response).iter().map(|c| delta(c)));
                        body.push(format!("data: {}\n\n", serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}]})));
                        body.push("data: [DONE]\n\n".into());
                    }
                    "http_error" => {
                        let status = response["status"].as_u64().unwrap();
                        body.push(format!("HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}", response["body"]));
                    }
                    "truncated" => { body.push(ok.into()); body.extend(chunks(&response).iter().map(|c| delta(c))); }
                    "provider_error" => { body.push(ok.into()); body.push(format!("data: {}\n\n", serde_json::json!({"error":{"message":response["message"]}}))); }
                    "hang" => {
                        // Hold the connection open; detect the client dropping it.
                        let mut probe = [0u8; 1];
                        let _ = sock.read(&mut probe).await;
                        st.gone.fetch_add(1, Ordering::SeqCst);
                        return;
                    }
                    other => panic!("unsupported fixture kind {other}"),
                }
                for part in body {
                    if sock.write_all(part.as_bytes()).await.is_err() { st.gone.fetch_add(1, Ordering::SeqCst); return; }
                    let _ = sock.flush().await;
                }
            });
        }
    });
    (Route { id: route.into(), model: "fixture".into(), base_url: format!("http://127.0.0.1:{port}/v1"), api_key_env: String::new(), extra_body: Value::Null, direct: false }, stats)
}

async fn run(routes: &[&str], race_at_start: bool) -> (Vec<Event>, Vec<Arc<Stats>>) {
    let mut built = Vec::new();
    let mut stats = Vec::new();
    for r in routes { let (route, s) = serve(r).await; built.push(route); stats.push(s); }
    let order = built.iter().map(|r| r.id.clone()).collect();
    let health = fast_responder::HealthConfig { log_path: None, ..Default::default() };
    let core = Core::new(Config { routes: built, order, first_token_timeout_ms: 400, http_race_at_start: race_at_start, mode: EngineMode::HttpOnly, health, ..Config::default() }).unwrap();
    let mut turn = core.respond("随便聊聊", CancellationToken::new());
    let mut events = Vec::new();
    while let Some(e) = tokio::time::timeout(Duration::from_secs(10), turn.next()).await.expect("core turn hung") {
        let end = e.is_terminal();
        events.push(e);
        if end { break; }
    }
    (events, stats)
}

fn done(events: &[Event]) -> (String, Option<String>) {
    match events.last() { Some(Event::Done { text, timings }) => (text.clone(), timings.route.clone()), other => panic!("not done: {other:?} in {events:?}") }
}

#[tokio::test]
async fn fixture_fast_route_beats_slow_route_at_start() {
    let started = Instant::now();
    let (events, stats) = run(&["slow", "fast"], true).await;
    let (text, route) = done(&events);
    assert_eq!(text, "快路线先到。第二句也来了。");
    assert_eq!(route.as_deref(), Some("fast"));
    assert!(started.elapsed() < Duration::from_millis(2500));
    assert_eq!(stats[0].requests.load(Ordering::SeqCst), 1, "slow route was not raced");
}

#[tokio::test]
async fn fixture_errors_and_hang_fail_over_to_the_healthy_route() {
    let (events, stats) = run(&["broken", "provider-error", "hung", "fast"], false).await;
    let (_, route) = done(&events);
    assert_eq!(route.as_deref(), Some("fast"));
    for s in &stats { assert_eq!(s.requests.load(Ordering::SeqCst), 1); }
    // The hung loser's connection is dropped once the winner finishes.
    let deadline = Instant::now() + Duration::from_secs(5);
    while stats[2].gone.load(Ordering::SeqCst) == 0 { assert!(Instant::now() < deadline, "hung route never cancelled"); tokio::time::sleep(Duration::from_millis(20)).await; }
}

#[tokio::test]
async fn fixture_all_routes_failing_is_an_error_not_a_reply() {
    let (events, _) = run(&["broken", "provider-error", "truncated"], true).await;
    assert!(matches!(events.last(), Some(Event::Error { .. })), "{events:?}");
}
