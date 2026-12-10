//! In-process `codex app-server` peer (Luna) scripted by a fixture. Only the
//! upstream process is replaced: the core's JSON-RPC client, steer/interrupt
//! handling, native tool transport and the host tool executor are real.
use super::{Fixture, Script, Seen};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CodexResponse {
    Reply { deltas: Vec<String>, #[serde(default)] delta_delay_ms: u64, #[serde(default)] first_delay_ms: u64 },
    /// Call the host's `xiaodai_control` tool, wait for its receipt, then answer.
    ToolCall { arguments: Value, #[serde(default)] then: Vec<String> },
    /// The turn completes with status `failed`.
    Fail { message: String },
    /// Answer only 〔转交〕 (hand the turn to OpenCode).
    Handoff,
    /// Never answer until interrupted.
    Hang,
}

#[derive(Default)]
pub struct CodexLog {
    pub methods: Mutex<Vec<String>>,
    pub turn_inputs: Mutex<Vec<String>>,
    pub tool_replies: Mutex<Vec<Value>>,
    pub interrupts: AtomicUsize,
    pub spawns: AtomicUsize,
    pub answered_by: Mutex<Vec<String>>,
}

pub fn connector(fixture: Fixture) -> (fast_responder::codex::Connector, Arc<CodexLog>) {
    assert_eq!(fixture.provider, "codex-app-server", "{} is not a codex fixture", fixture.id);
    let script = Arc::new(Script::new(fixture));
    let log = Arc::new(CodexLog::default());
    let log2 = log.clone();
    let connector: fast_responder::codex::Connector = Arc::new(move || {
        log2.spawns.fetch_add(1, Ordering::SeqCst);
        let (client, server) = tokio::io::duplex(1 << 16);
        tokio::spawn(serve(server, script.clone(), log2.clone()));
        let (r, w) = tokio::io::split(client);
        Ok((Box::pin(r) as fast_responder::codex::BoxRead, Box::pin(w) as fast_responder::codex::BoxWrite))
    });
    (connector, log)
}

async fn serve(io: tokio::io::DuplexStream, script: Arc<Script>, log: Arc<CodexLog>) {
    let (r, mut w) = tokio::io::split(io);
    let (out, mut out_rx) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        while let Some(v) = out_rx.recv().await {
            if w.write_all(format!("{v}\n").as_bytes()).await.is_err() { return; }
        }
    });
    let interrupted: Arc<Mutex<HashSet<String>>> = Default::default();
    let waiting: Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>> = Default::default();
    let mut lines = BufReader::new(r).lines();
    let (mut threads, mut turns) = (0usize, 0usize);
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        let id = v["id"].clone();
        let Some(method) = v["method"].as_str().map(str::to_owned) else {
            // Reply to one of our server requests (a host tool receipt).
            if let Some(tx) = id.as_str().and_then(|i| waiting.lock().unwrap().remove(i)) { let _ = tx.send(v.clone()); }
            continue;
        };
        log.methods.lock().unwrap().push(method.clone());
        let reply = |result: Value| json!({"id": id, "result": result});
        match method.as_str() {
            "initialize" => { out.send(reply(json!({"userAgent":"fake-codex/1.0"}))).ok(); }
            "account/read" => { out.send(reply(json!({"account":{"type":"chatgpt","planType":"pro"},"requiresOpenaiAuth":true}))).ok(); }
            "model/list" => { out.send(reply(json!({"data":[{"id":"gpt-6-luna","model":"gpt-6-luna","displayName":"GPT-6-Luna","hidden":false,"isDefault":true,
                "defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low","description":""},{"reasoningEffort":"medium","description":""}]}],"nextCursor":null}))).ok(); }
            "thread/start" => { threads += 1; out.send(reply(json!({"thread":{"id":format!("th-{threads}")},"model":v["params"]["model"]}))).ok(); }
            "turn/steer" => { out.send(json!({"id": id, "error": {"code": -32600, "message": "fake codex does not steer"}})).ok(); }
            "turn/interrupt" => {
                log.interrupts.fetch_add(1, Ordering::SeqCst);
                let turn = v["params"]["turnId"].as_str().unwrap_or_default().to_owned();
                interrupted.lock().unwrap().insert(turn);
                out.send(reply(json!({}))).ok();
            }
            "turn/start" => {
                turns += 1;
                let thread = v["params"]["threadId"].as_str().unwrap_or_default().to_owned();
                let turn = format!("tu-{turns}");
                let text = v["params"]["input"].as_array().into_iter().flatten().filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n");
                log.turn_inputs.lock().unwrap().push(text.clone());
                // Luna's input is host context + the utterance; the utterance is last.
                let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").to_owned();
                let picked = script.pick::<CodexResponse>(&Seen { last_user: &text, prompt: &text, index: turns - 1, route: "" })
                    .unwrap_or(CodexResponse::Fail { message: "no fixture rule matched".into() });
                let _ = last;
                *log.answered_by.lock().unwrap() = script.answered_by();
                out.send(reply(json!({"turn":{"id":turn,"status":"inProgress","items":[]}}))).ok();
                tokio::spawn(run_turn(out.clone(), thread, turn, turns, picked, interrupted.clone(), waiting.clone(), log.clone()));
            }
            _ => { if !id.is_null() { out.send(reply(json!({}))).ok(); } }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_turn(out: mpsc::UnboundedSender<Value>, thread: String, turn: String, n: usize, response: CodexResponse,
    interrupted: Arc<Mutex<HashSet<String>>>, waiting: Arc<Mutex<HashMap<String, oneshot::Sender<Value>>>>, log: Arc<CodexLog>) {
    let note = |m: &str, mut p: Value| { p["threadId"] = json!(thread); p["turnId"] = json!(turn); json!({"method": m, "params": p}) };
    let done = |status: &str, error: Option<&str>| {
        let mut t = json!({"id": turn, "status": status, "items": []});
        if let Some(e) = error { t["error"] = json!({"message": e}); }
        json!({"method":"turn/completed","params":{"threadId": thread, "turn": t}})
    };
    let is_interrupted = || interrupted.lock().unwrap().contains(&turn);
    out.send(note("turn/started", json!({}))).ok();
    out.send(note("item/started", json!({"item":{"type":"userMessage","id":format!("u{n}")}}))).ok();
    let item = format!("m{n}");
    let speak = |deltas: &[String]| {
        out.send(note("item/started", json!({"item":{"type":"agentMessage","id":item,"text":""}}))).ok();
        for d in deltas { out.send(note("item/agentMessage/delta", json!({"itemId": item, "delta": d}))).ok(); }
        out.send(note("item/completed", json!({"item":{"type":"agentMessage","id":item,"text":deltas.concat()}}))).ok();
    };
    match response {
        CodexResponse::Reply { deltas, delta_delay_ms, first_delay_ms } => {
            tokio::time::sleep(Duration::from_millis(first_delay_ms)).await;
            out.send(note("item/started", json!({"item":{"type":"agentMessage","id":item,"text":""}}))).ok();
            let mut said = String::new();
            for (i, d) in deltas.iter().enumerate() {
                if i > 0 && delta_delay_ms > 0 { tokio::time::sleep(Duration::from_millis(delta_delay_ms)).await; }
                if is_interrupted() { out.send(done("interrupted", None)).ok(); return; }
                said.push_str(d);
                out.send(note("item/agentMessage/delta", json!({"itemId": item, "delta": d}))).ok();
            }
            out.send(note("item/completed", json!({"item":{"type":"agentMessage","id":item,"text":said}}))).ok();
            out.send(done("completed", None)).ok();
        }
        CodexResponse::ToolCall { arguments, then } => {
            let rid = format!("tool-{n}");
            let (tx, rx) = oneshot::channel();
            waiting.lock().unwrap().insert(rid.clone(), tx);
            out.send(json!({"id": rid, "method":"item/tool/call","params":{"threadId": thread, "turnId": turn, "callId": format!("call-{n}"),
                "tool":"xiaodai_control","arguments": arguments}})).ok();
            match tokio::time::timeout(Duration::from_secs(20), rx).await {
                Ok(Ok(receipt)) => log.tool_replies.lock().unwrap().push(receipt),
                _ => { out.send(done("failed", Some("tool receipt never arrived"))).ok(); return; }
            }
            if is_interrupted() { out.send(done("interrupted", None)).ok(); return; }
            if !then.is_empty() { speak(&then); }
            out.send(done("completed", None)).ok();
        }
        CodexResponse::Fail { message } => { out.send(done("failed", Some(&message))).ok(); }
        CodexResponse::Handoff => { speak(&[crate::brain::fast_core::ESCALATE_MARK.to_owned()]); out.send(done("completed", None)).ok(); }
        CodexResponse::Hang => {
            for _ in 0..3000 {
                if is_interrupted() { out.send(done("interrupted", None)).ok(); return; }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
    }
}
