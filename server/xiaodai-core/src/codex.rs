//! Codex engine: one long-lived `codex app-server --stdio` child, newline-delimited JSON-RPC
//! (the `jsonrpc` field is omitted, as the app-server expects). Own thin client; no code copied
//! from other projects. Protocol checked against `codex app-server generate-json-schema`.
//!
//! - Uses the user's existing Codex login (CODEX_HOME / ~/.codex); never reads token files.
//! - Threads run with cwd = workspace root, `workspace-write` sandbox (writable root = workspace
//!   root, network on), approval policy `never`. Any approval request that still arrives is
//!   accepted only if everything it touches is inside the workspace root, else declined.
//! - Unknown server requests get a JSON-RPC error so a turn can never stall.
use crate::client::AttemptMsg;
use crate::config::{BargeIn, CodexConfig};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot, Notify};
use tokio_util::sync::CancellationToken;

pub type BoxRead = Pin<Box<dyn AsyncRead + Send>>;
pub type BoxWrite = Pin<Box<dyn AsyncWrite + Send>>;
/// Produces the (stdout, stdin) of an app-server. Used by tests to plug in a fake server.
pub type Connector = Arc<dyn Fn() -> Result<(BoxRead, BoxWrite), String> + Send + Sync>;

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

// ---------------------------------------------------------------------------------------------
// Workspace policy for server-initiated requests
// ---------------------------------------------------------------------------------------------

/// Lexical normalisation (`.`/`..`), relative paths resolved against `base`, `~/` expanded.
pub fn normalize(path: &str, base: &Path) -> PathBuf {
    let p = if let Some(rest) = path.strip_prefix("~/") {
        std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(rest)
    } else {
        PathBuf::from(path)
    };
    let p = if p.is_absolute() { p } else { base.join(p) };
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Minimal POSIX-ish word splitter (quotes and backslashes) for approval checks.
pub fn shell_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut chars = s.chars();
    let (mut sq, mut dq) = (false, false);
    while let Some(c) = chars.next() {
        match c {
            '\'' if !dq => { sq = !sq; has = true; }
            '"' if !sq => { dq = !dq; has = true; }
            '\\' if !sq => { if let Some(n) = chars.next() { cur.push(n); has = true; } }
            c if c.is_whitespace() && !sq && !dq => {
                if has { out.push(std::mem::take(&mut cur)); has = false; }
            }
            ';' | '|' | '&' if !sq && !dq => {
                if has { out.push(std::mem::take(&mut cur)); has = false; }
            }
            c => { cur.push(c); has = true; }
        }
    }
    if has { out.push(cur); }
    out
}

#[derive(Clone, Debug)]
pub struct WorkspacePolicy {
    root: PathBuf,
    root_canon: Option<PathBuf>,
    /// MCP server whose elicitations (tool-call confirmations) are accepted: the Grok Bot
    /// delegate when enabled. Every other server's elicitation is declined.
    delegate_server: Option<String>,
}

impl WorkspacePolicy {
    pub fn new(root: &Path) -> Self {
        let root = normalize(&root.to_string_lossy(), Path::new("/"));
        let root_canon = std::fs::canonicalize(&root).ok();
        Self { root, root_canon, delegate_server: None }
    }

    /// Accept elicitations from this MCP server only (the Grok Bot delegate).
    pub fn with_delegate(mut self, server: Option<&str>) -> Self {
        self.delegate_server = server.map(str::to_owned);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Is `path` (relative to `base`, default the root) inside the workspace root?
    pub fn inside(&self, path: &str, base: Option<&Path>) -> bool {
        let p = normalize(path, base.unwrap_or(&self.root));
        if p.starts_with(&self.root) {
            return true;
        }
        if let (Some(rc), Ok(pc)) = (&self.root_canon, std::fs::canonicalize(&p)) {
            return pc.starts_with(rc);
        }
        false
    }

    /// Command approval: cwd inside root and no path-looking argument pointing outside it.
    pub fn command_ok(&self, command: &Value, cwd: Option<&str>) -> bool {
        let Some(cwd) = cwd.filter(|c| !c.is_empty()) else { return false };
        if !self.inside(cwd, None) {
            return false;
        }
        let base = normalize(cwd, &self.root);
        let words: Vec<String> = match command {
            Value::String(s) => shell_words(s),
            Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
            _ => return false,
        };
        // Skip the program itself (e.g. /bin/ls); check every path-like argument.
        words.iter().skip(1).all(|w| {
            let w = w.split_once('=').map(|(_, v)| v).filter(|v| v.starts_with('/') || v.starts_with('~')).unwrap_or(w);
            let pathish = w.starts_with('/') || w.starts_with("~/") || w.starts_with("..") || w.contains("/../");
            !pathish || self.inside(w, Some(&base))
        })
    }

    fn all_inside<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> bool {
        let mut any = false;
        for p in paths {
            any = true;
            if !self.inside(p, None) {
                return false;
            }
        }
        any
    }

    /// Answer one server-initiated request. Returns (result-or-error, short audit note).
    pub fn handle(&self, method: &str, p: &Value, file_items: &HashMap<String, Vec<String>>) -> (Result<Value, (i64, String)>, String) {
        let yes_no = |ok: bool, yes: &str, no: &str| if ok { yes.to_owned() } else { no.to_owned() };
        match method {
            "item/commandExecution/requestApproval" => {
                let ok = self.command_ok(&p["command"], p["cwd"].as_str());
                let d = yes_no(ok, "accept", "decline");
                (Ok(json!({ "decision": d })), format!("{method}: {d}"))
            }
            "execCommandApproval" => {
                let ok = self.command_ok(&p["command"], p["cwd"].as_str());
                let d = yes_no(ok, "approved", "denied");
                (Ok(json!({ "decision": d })), format!("{method}: {d}"))
            }
            "item/fileChange/requestApproval" => {
                let mut paths: Vec<&str> = file_items.get(p["itemId"].as_str().unwrap_or("")).map(|v| v.iter().map(String::as_str).collect()).unwrap_or_default();
                if let Some(g) = p["grantRoot"].as_str() {
                    paths.push(g);
                }
                let ok = self.all_inside(paths);
                let d = yes_no(ok, "accept", "decline");
                (Ok(json!({ "decision": d })), format!("{method}: {d}"))
            }
            "applyPatchApproval" => {
                let keys: Vec<&str> = p["fileChanges"].as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default();
                let mut keys = keys;
                if let Some(g) = p["grantRoot"].as_str() {
                    keys.push(g);
                }
                let ok = self.all_inside(keys);
                let d = yes_no(ok, "approved", "denied");
                (Ok(json!({ "decision": d })), format!("{method}: {d}"))
            }
            "item/permissions/requestApproval" => {
                let mut paths = Vec::new();
                collect_strings(&p["permissions"]["fileSystem"], &mut paths);
                let ok = paths.iter().all(|s| self.inside(s, None));
                let granted = if ok {
                    let mut g = serde_json::Map::new();
                    for k in ["fileSystem", "network"] {
                        if !p["permissions"][k].is_null() {
                            g.insert(k.into(), p["permissions"][k].clone());
                        }
                    }
                    Value::Object(g)
                } else {
                    json!({})
                };
                (Ok(json!({ "permissions": granted, "scope": "turn" })), format!("{method}: {}", yes_no(ok, "granted", "declined")))
            }
            "currentTime/read" => {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                (Ok(json!({ "currentTimeAt": now })), format!("{method}: answered"))
            }
            "item/tool/requestUserInput" => (Ok(json!({ "answers": {} })), format!("{method}: no answers")),
            "mcpServer/elicitation/request" => {
                let server = p["serverName"].as_str().unwrap_or("");
                if self.delegate_server.as_deref().is_some_and(|d| d == server) {
                    (Ok(json!({ "action": "accept", "content": {} })), format!("{method}: accept ({server})"))
                } else {
                    (Ok(json!({ "action": "decline" })), format!("{method}: decline"))
                }
            }
            "item/tool/call" => (Ok(json!({ "contentItems": [], "success": false })), format!("{method}: unsupported")),
            _ => (Err((-32601, format!("{method} is not supported by xiaodai core"))), format!("{method}: error")),
        }
    }
}

/// Collect path-like strings from a permissions profile (keys `path`, `read`, `write`, entries...).
fn collect_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if s.starts_with('/') || s.starts_with('~') || s.starts_with('.') => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| collect_strings(x, out)),
        Value::Object(m) => m.values().for_each(|x| collect_strings(x, out)),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// JSON-RPC connection
// ---------------------------------------------------------------------------------------------

type PendingMap = Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>;
type SubMap = Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>;
const MAX_RPC_LINE: usize = 512 * 1024;
const MAX_RPC_PENDING: usize = 32;
const MAX_RPC_OUTGOING: usize = 32;
const MAX_RPC_SUBSCRIPTIONS: usize = 4;
const MAX_RPC_NOTIFICATIONS: usize = 64;

/// Dropping a cancelled request removes its waiter even if the server never
/// answers. Capacity cannot be held forever by abandoned timeout futures.
struct PendingRequest { pending: PendingMap, id: i64 }
impl Drop for PendingRequest {
    fn drop(&mut self) { self.pending.lock().unwrap().remove(&self.id); }
}

pub struct RpcConn {
    out: mpsc::Sender<String>,
    next_id: AtomicI64,
    pending: PendingMap,
    subs: SubMap,
    alive: Arc<AtomicBool>,
    closed: CancellationToken,
    failure: Arc<Mutex<Option<&'static str>>>,
    /// Audit trail of server-request decisions (method + decision only).
    pub audit: Arc<Mutex<Vec<String>>>,
    _child: Mutex<Option<tokio::process::Child>>,
}

impl RpcConn {
    /// Wrap an app-server's stdout (`reader`) and stdin (`writer`).
    pub fn from_io(reader: BoxRead, writer: BoxWrite, policy: WorkspacePolicy) -> Self {
        let (out, out_rx) = mpsc::channel::<String>(MAX_RPC_OUTGOING);
        let pending: PendingMap = Default::default();
        let subs: SubMap = Default::default();
        let alive = Arc::new(AtomicBool::new(true));
        let closed = CancellationToken::new();
        let failure=Arc::new(Mutex::new(None));
        let audit: Arc<Mutex<Vec<String>>> = Default::default();
        tokio::spawn(writer_loop(writer,out_rx,closed.clone(),failure.clone()));
        tokio::spawn(reader_loop(reader, pending.clone(), subs.clone(), out.clone(), policy, alive.clone(), closed.clone(), audit.clone(),failure.clone()));
        Self { out, next_id: AtomicI64::new(1), pending, subs, alive, closed, failure, audit, _child: Mutex::new(None) }
    }

    pub fn spawn(bin: &Path, args: &[String], policy: WorkspacePolicy) -> Result<Self, String> {
        let mut cmd = tokio::process::Command::new(bin);
        cmd.arg("app-server").arg("--stdio").args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let conn = Self::from_io(Box::pin(stdout), Box::pin(stdin), policy);
        *conn._child.lock().unwrap() = Some(child);
        Ok(conn)
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst) && !self.closed.is_cancelled()
    }

    fn failure_text(&self) -> &'static str {
        self.failure.lock().unwrap().unwrap_or("codex app-server exited")
    }

    /// Fires when the app-server's stdout closes (child exited / crashed).
    pub fn closed(&self) -> CancellationToken {
        self.closed.clone()
    }

    pub async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        if !self.is_alive() {
            return Err("codex app-server is not running".into());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        let line = json!({ "id": id, "method": method, "params": params }).to_string();
        if line.len()>MAX_RPC_LINE {return Err("codex request exceeds byte budget".into());}
        {
            let mut pending=self.pending.lock().unwrap();
            if pending.len()>=MAX_RPC_PENDING {return Err("codex request queue is full".into());}
            pending.insert(id,tx);
        }
        let _pending=PendingRequest{pending:self.pending.clone(),id};
        self.out.try_send(line).map_err(|_|"codex write queue is full or closed")?;
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(format!("{method}: {e}")),
            Ok(Err(_)) => Err(format!("{method}: {}",self.failure_text())),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(format!("{method}: timed out after {} ms", timeout.as_millis()))
            }
        }
    }

    pub fn notify(&self, method: &str, params: Value) {
        let line=json!({ "method": method, "params": params }).to_string();
        if line.len()>MAX_RPC_LINE || self.out.try_send(line).is_err() {
            *self.failure.lock().unwrap()=Some("codex notification queue overflow");
            self.closed.cancel();
        }
    }

    /// Route notifications carrying `params.threadId == thread_id` to the returned receiver.
    pub fn subscribe(&self, thread_id: &str) -> mpsc::Receiver<Value> {
        let (tx, rx) = mpsc::channel(MAX_RPC_NOTIFICATIONS);
        if self.is_alive() {
            let mut subs=self.subs.lock().unwrap();
            if subs.len()<MAX_RPC_SUBSCRIPTIONS && !subs.contains_key(thread_id) {
                subs.insert(thread_id.to_owned(), tx);
            } else {
                *self.failure.lock().unwrap()=Some("codex subscription capacity or ownership conflict");
                self.closed.cancel();
            }
        }
        rx
    }

    pub fn unsubscribe(&self, thread_id: &str) {
        self.subs.lock().unwrap().remove(thread_id);
    }
}

async fn writer_loop(mut w: BoxWrite, mut rx: mpsc::Receiver<String>,closed:CancellationToken,failure:Arc<Mutex<Option<&'static str>>>) {
    loop {
        let message=tokio::select!{biased;_ = closed.cancelled()=>break,message=rx.recv()=>message};
        let Some(mut line)=message else{break};
        line.push('\n');
        let write=async {w.write_all(line.as_bytes()).await?;w.flush().await};
        let result=tokio::select!{biased;_ = closed.cancelled()=>break,result=tokio::time::timeout(Duration::from_secs(3),write)=>result};
        if !matches!(result,Ok(Ok(()))) {
            *failure.lock().unwrap()=Some("codex write failed or timed out");
            break;
        }
    }
    closed.cancel();
}

#[allow(clippy::too_many_arguments)]
async fn reader_loop(
    r: BoxRead,
    pending: PendingMap,
    subs: SubMap,
    out: mpsc::Sender<String>,
    policy: WorkspacePolicy,
    alive: Arc<AtomicBool>,
    closed: CancellationToken,
    audit: Arc<Mutex<Vec<String>>>,
    failure: Arc<Mutex<Option<&'static str>>>,
) {
    let mut reader = BufReader::new(r);
    // fileChange item id -> paths, learned from item/started so approvals can be checked.
    let mut file_items: HashMap<String, Vec<String>> = HashMap::new();
    loop {
        let mut bytes=Vec::new();
        let mut limited=(&mut reader).take(MAX_RPC_LINE as u64+1);
        let read=tokio::select!{biased;_ = closed.cancelled()=>break,read=limited.read_until(b'\n',&mut bytes)=>read};
        if !matches!(read,Ok(n) if n>0) {break;}
        if bytes.len()>MAX_RPC_LINE {
            *failure.lock().unwrap()=Some("codex input line exceeds byte budget");break;
        }
        let Ok(line)=std::str::from_utf8(&bytes) else{continue};
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let method = v.get("method").and_then(Value::as_str);
        let id = v.get("id").filter(|i| !i.is_null()).cloned();
        match (method, id) {
            (Some(m), Some(id)) => {
                if m=="item/tool/call" {
                    if let Some(tx)=v["params"]["threadId"].as_str().and_then(|tid|subs.lock().ok()?.get(tid).cloned()) {
                        if tx.try_send(v.clone()).is_err(){*failure.lock().unwrap()=Some("codex tool queue overflow");break;}
                        continue;
                    }
                }
                let (res, note) = policy.handle(m, &v["params"], &file_items);
                {let mut entries=audit.lock().unwrap();if entries.len()==128{entries.remove(0);}entries.push(note);}
                let msg = match res {
                    Ok(r) => json!({ "id": id, "result": r }),
                    Err((code, message)) => json!({ "id": id, "error": { "code": code, "message": message } }),
                };
                let reply=msg.to_string();
                if reply.len()>MAX_RPC_LINE || out.try_send(reply).is_err() {
                    *failure.lock().unwrap()=Some("codex response queue overflow");break;
                }
            }
            (Some(m), None) => {
                if m == "item/started" || m == "item/completed" {
                    let item = &v["params"]["item"];
                    if item["type"] == "fileChange" {
                        let paths = item["changes"].as_array().map(|a| a.iter().filter_map(|c| c["path"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
                        if let Some(iid) = item["id"].as_str() {
                            if file_items.len()>=256 && !file_items.contains_key(iid) {
                                *failure.lock().unwrap()=Some("codex file item budget exceeded");break;
                            }
                            file_items.insert(iid.to_owned(), paths);
                        }
                    }
                }
                if let Some(tid) = v["params"]["threadId"].as_str() {
                    let tx = subs.lock().unwrap().get(tid).cloned();
                    if let Some(tx) = tx {
                        if tx.try_send(v).is_err() {
                            *failure.lock().unwrap()=Some("codex notification queue overflow");break;
                        }
                    }
                }
            }
            (None, Some(id)) => {
                if let Some(i) = id.as_i64() {
                    let tx = pending.lock().unwrap().remove(&i);
                    if let Some(tx) = tx {
                        let r = match v.get("error").filter(|e| !e.is_null()) {
                            Some(e) => Err(e["message"].as_str().map(str::to_owned).unwrap_or_else(|| e.to_string())),
                            None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                        };
                        let _ = tx.send(r);
                    }
                }
            }
            _ => {}
        }
    }
    alive.store(false, Ordering::SeqCst);
    pending.lock().unwrap().clear(); // drops senders: waiters see "exited"
    subs.lock().unwrap().clear(); // closes turn streams
    closed.cancel();
}

// ---------------------------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub display_name: String,
    pub efforts: Vec<String>,
    pub default_effort: String,
}

/// Cold-start report (no secrets: account type/plan only).
#[derive(Clone, Debug, Default, Serialize)]
pub struct CodexWarmup {
    pub binary: String,
    pub user_agent: String,
    pub spawn_to_initialized_ms: f64,
    pub account: String,
    pub account_read_ms: f64,
    pub model_list_ms: f64,
    pub models: Vec<ModelInfo>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub efforts: Vec<String>,
    /// Model catalog source: "static <path>" (no remote refresh) or "remote (...)".
    pub catalog: String,
    pub thread_start_ms: f64,
    pub prime_turn_ms: Option<f64>,
    pub total_ms: f64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct InterruptStats {
    pub turn_id: String,
    /// cancel observed -> `turn/interrupt` written.
    pub cancel_to_interrupt_sent_ms: f64,
    /// cancel observed -> `turn/completed` received.
    pub cancel_to_completed_ms: Option<f64>,
    pub final_status: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct SteerStats {
    pub turn_id: String,
    /// `turn/steer` written -> its response received.
    pub ack_ms: f64,
    /// `turn/steer` written -> first visible token of the steered answer.
    pub first_token_ms: Option<f64>,
    pub ok: bool,
    pub error: Option<String>,
}

/// Where the running turn currently delivers its output. A steer hands it to the follow-up caller.
struct Sink {
    idx: usize,
    tx: mpsc::UnboundedSender<(usize, AttemptMsg)>,
    cancel: CancellationToken,
    budget: Arc<Mutex<(usize,usize,bool)>>,
}

impl Sink {
    fn new(idx:usize,tx:mpsc::UnboundedSender<(usize,AttemptMsg)>,cancel:CancellationToken)->Self {
        Self{idx,tx,cancel,budget:Default::default()}
    }
    fn send(&self, m: AttemptMsg) {
        let bytes=match &m {AttemptMsg::Token(text)|AttemptMsg::Failed(text)|AttemptMsg::Network(text)=>text.len(),_=>0};
        let mut budget=self.budget.lock().unwrap();
        if budget.2 {return;}
        if budget.0>=2048 || budget.1.saturating_add(bytes)>256*1024 {
            budget.2=true;
            let _=self.tx.send((self.idx,AttemptMsg::Failed("codex semantic stream exceeded its budget".into())));
            self.cancel.cancel();
            return;
        }
        budget.0+=1;budget.1+=bytes;
        let _ = self.tx.send((self.idx, m));
    }
}

/// Notifications kept while a `turn/steer` request is in flight. The reader may deliver
/// the steer's userMessage before the RPC waiter resumes; those events stay here until
/// the ACK commits the handoff or the request is withdrawn.
const STEER_HOLD_LIMIT: usize = 64;

enum SteerHold {
    /// Request written, ACK not applied. `run_turn` appends instead of publishing.
    Armed { id: u64, buffered: VecDeque<Value>, overflow: bool },
    /// ACK is being applied. Still buffers so nothing is published between the take and the sink swap.
    Sealing { id: u64, buffered: VecDeque<Value>, overflow: bool },
    /// ACK accepted and the sink already belongs to the new owner. `run_turn` drains `buffered`.
    Ready { id: u64, buffered: VecDeque<Value>, overflow: bool },
    /// ACK rejected, timed out, or the turn was already sealed/cancelled. `replay` is the
    /// pre-steer prefix; steer output is not in it.
    Dropped { replay: VecDeque<Value>, suppress_after: bool },
}

enum HoldTake {
    Idle,
    /// Still collecting. Do not publish.
    Buffering,
    Events { events: VecDeque<(u64, Value)>, suppress_after: bool },
    Overflow,
}

fn is_user_message(v: &Value) -> bool {
    v["method"] == "item/started" && v["params"]["item"]["type"] == "userMessage"
}

fn is_turn_terminal(v: &Value) -> bool {
    v["method"] == "turn/completed"
}

/// A userMessage clears the pending flag only for the steer that captured it.
/// Epoch 0 is an untagged event that arrived after that steer had already committed.
fn user_message_clears_pending(pending: bool, current_epoch: u64, event_epoch: u64) -> bool {
    pending && current_epoch != 0 && (event_epoch == 0 || event_epoch == current_epoch)
}

fn output_visible(act: &Active, live: bool) -> bool {
    live && !act.steer_pending.load(Ordering::SeqCst) && !act.steer_suppress.load(Ordering::SeqCst)
}

fn push_limited(buffered: &mut VecDeque<Value>, overflow: &mut bool, v: Value) {
    if buffered.len() >= STEER_HOLD_LIMIT {
        if is_turn_terminal(&v) {
            if let Some(pos) = buffered.iter().rposition(|e| !is_turn_terminal(e)) {
                buffered.remove(pos);
            } else {
                buffered.pop_front();
            }
            buffered.push_back(v);
        } else {
            *overflow = true;
        }
        return;
    }
    buffered.push_back(v);
}

/// Keep the pre-steer prefix and one terminal. Drop the steer userMessage and everything
/// that follows it, except the terminal that lets the original turn finish.
fn withdraw_buffer(buffered: VecDeque<Value>) -> (VecDeque<Value>, bool) {
    let mut replay = VecDeque::new();
    let mut suppress_after = false;
    let mut terminal = None;
    for v in buffered {
        if !suppress_after && is_user_message(&v) {
            suppress_after = true;
            continue;
        }
        if is_turn_terminal(&v) {
            terminal = Some(v);
            break;
        }
        if !suppress_after {
            replay.push_back(v);
        }
    }
    if let Some(v) = terminal {
        replay.push_back(v);
    }
    (replay, suppress_after)
}

fn buffer_sealed_without_steer(buffered: &VecDeque<Value>) -> bool {
    let mut saw_steer = false;
    for v in buffered {
        if is_user_message(v) {
            saw_steer = true;
        }
        if is_turn_terminal(v) && !saw_steer {
            return true;
        }
    }
    false
}

fn hold_is_buffering(hold: &Option<SteerHold>) -> bool {
    matches!(hold, Some(SteerHold::Armed { .. } | SteerHold::Sealing { .. }))
}

fn push_buffered(act: &Active, v: Value) -> Result<(), Value> {
    let mut slot = act.steer_hold.lock().unwrap();
    match slot.as_mut() {
        Some(SteerHold::Armed { buffered, overflow, .. } | SteerHold::Sealing { buffered, overflow, .. }) => {
            push_limited(buffered, overflow, v);
            Ok(())
        }
        // A notification that arrives after the ACK still belongs to this handoff.
        // Keep it behind events already buffered so a terminal cannot overtake its userMessage.
        Some(SteerHold::Ready { buffered, overflow, .. }) => {
            push_limited(buffered, overflow, v);
            Ok(())
        }
        _ => Err(v),
    }
}

async fn hold_slot_clear(act: &Active, cancel: &CancellationToken) -> bool {
    let deadline = tokio::time::sleep(Duration::from_secs(2));
    tokio::pin!(deadline);
    loop {
        if cancel.is_cancelled() || act.finishing.load(Ordering::SeqCst) || act.done.is_cancelled() || act.interrupt.is_cancelled() {
            return false;
        }
        if act.steer_hold.lock().unwrap().is_none() {
            return true;
        }
        tokio::select! {
            _ = act.changed.notified() => {}
            _ = act.done.cancelled() => return false,
            _ = cancel.cancelled() => return false,
            _ = &mut deadline => return false,
        }
    }
}

fn take_hold(act: &Active) -> HoldTake {
    let taken = {
        let mut slot = act.steer_hold.lock().unwrap();
        match slot.as_ref() {
            Some(SteerHold::Ready { .. } | SteerHold::Dropped { .. }) => slot.take(),
            Some(SteerHold::Armed { .. } | SteerHold::Sealing { .. }) => return HoldTake::Buffering,
            None => return HoldTake::Idle,
        }
    };
    // The next steer waits until this slot is empty.
    act.changed.notify_one();
    match taken {
        Some(SteerHold::Ready { overflow: true, .. }) => HoldTake::Overflow,
        Some(SteerHold::Ready { id, buffered, overflow: false }) => {
            HoldTake::Events { events: buffered.into_iter().map(|v| (id, v)).collect(), suppress_after: false }
        }
        Some(SteerHold::Dropped { replay, suppress_after }) => {
            HoldTake::Events { events: replay.into_iter().map(|v| (0, v)).collect(), suppress_after }
        }
        _ => HoldTake::Idle,
    }
}

/// The one in-flight turn on the conversation thread.
#[derive(Clone)]
struct Active {
    id: i64,
    turn_id: Option<String>,
    sink: Arc<Mutex<Sink>>,
    /// Wakes `run_turn` when the sink or claim changed.
    changed: Arc<tokio::sync::Notify>,
    /// A follow-up `respond` claimed this turn for a steer; while set, the old caller's cancel (e.g.
    /// dropping its `Turn`) no longer interrupts, only this token does.
    claim: Arc<Mutex<Option<CancellationToken>>>,
    /// Engine-requested interrupt (barge-in policy `interrupt`).
    interrupt: CancellationToken,
    /// After an accepted steer: drop deltas of the pre-steer answer until the steer's userMessage starts.
    steer_pending: Arc<AtomicBool>,
    /// Which accepted steer `steer_pending` belongs to. A buffered userMessage clears only this epoch.
    steer_epoch: Arc<AtomicU64>,
    /// Withdrawn steer output must not be published, including events that arrive after the barrier drops.
    steer_suppress: Arc<AtomicBool>,
    /// Request-scoped handoff. Installed before `turn/steer` is written so an early notification
    /// cannot be applied before the ACK commits or withdraws the sink swap.
    steer_hold: Arc<Mutex<Option<SteerHold>>>,
    steer_sent_at: Arc<Mutex<Option<Instant>>>,
    /// The turn completed while a steer was still pending (its text was never answered).
    steer_unanswered: Arc<AtomicBool>,
    /// Reject handover after a terminal while cleanup still owns the subscription.
    finishing: Arc<AtomicBool>,
    done: CancellationToken,
}

impl Active {
    fn new(id: i64, sink: Sink) -> Self {
        Self {
            id,
            turn_id: None,
            sink: Arc::new(Mutex::new(sink)),
            changed: Default::default(),
            claim: Default::default(),
            interrupt: CancellationToken::new(),
            steer_pending: Default::default(),
            steer_epoch: Default::default(),
            steer_suppress: Default::default(),
            steer_hold: Default::default(),
            steer_sent_at: Default::default(),
            steer_unanswered: Default::default(),
            finishing: Default::default(),
            done: CancellationToken::new(),
        }
    }

    /// The token whose cancellation interrupts the turn right now.
    fn effective_cancel(&self) -> CancellationToken {
        if let Some(c) = self.claim.lock().unwrap().clone() {
            return c;
        }
        self.sink.lock().unwrap().cancel.clone()
    }

    /// Still producing output for somebody (not finished, not being interrupted).
    fn live(&self) -> bool {
        !self.finishing.load(Ordering::SeqCst) && !self.done.is_cancelled()
            && !self.interrupt.is_cancelled() && !self.effective_cancel().is_cancelled()
    }
}

#[derive(Default)]
struct State {
    conn: Option<Arc<RpcConn>>,
    model: Option<String>,
    effort: Option<String>,
    /// The single conversation thread (None until init / after the child died).
    thread: Option<String>,
    thread_turns: u32,
    /// Only the owner of an uncancelled primer may publish a replacement.
    primer: Option<CancellationToken>,
    threads_started: u32,
    last_failure: Option<(Instant, String)>,
    warmup: Option<CodexWarmup>,
}

struct Inner {
    cfg: CodexConfig,
    policy: WorkspacePolicy,
    connector: Option<Connector>,
    state: tokio::sync::Mutex<State>,
    /// Serialises "steer or start a turn" so two utterances never race for the thread.
    gate: tokio::sync::Mutex<()>,
    active: Mutex<Option<Active>>,
    next_active: AtomicI64,
    next_steer: AtomicU64,
    /// Test barrier: when set, `run_turn` pauses after draining a committed steer buffer.
    apply_pause: Mutex<Option<Arc<Notify>>>,
    drained_ready: AtomicUsize,
    interrupt: Mutex<Option<InterruptStats>>,
    steer: Mutex<Option<SteerStats>>,
    inputs: Mutex<InputStats>,
    /// Health-probe thread: (connection identity, thread id). Separate from the conversation.
    probe: tokio::sync::Mutex<Option<(usize, String)>>,
    /// Set by `shutdown`: no (re)spawn until `reopen`.
    closed: std::sync::atomic::AtomicBool,
    /// Runtime replacement for `cfg.instructions` (persona reload); None = use the config.
    instructions: std::sync::RwLock<Option<String>>,
}

impl Inner {
    fn clear_active(&self, id: i64) {
        let mut g = self.active.lock().unwrap();
        if g.as_ref().is_some_and(|a| a.id == id) {
            *g = None;
        }
    }
}

#[derive(Clone)]
pub struct CodexEngine {
    inner: Arc<Inner>,
}

const EFFORT_RANK: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];

fn norm_model(s: &str) -> String {
    s.trim().to_lowercase().replace([' ', '_'], "-")
}

/// The health-probe utterance (on the probe thread only).
pub const PROBE_TEXT: &str = "健康检查：只回复一个字“好”。";

/// Default binary: `XIAODAI_CODEX_BIN`, else /usr/local/bin/codex, else the ChatGPT app's bundled
/// codex, else the node-installed codex in ~/working/codex-cli, else `codex` on PATH.
///
/// /usr/local/bin/codex needs 0.169+ for gpt-6-luna: 0.153.4 was rejected by the ChatGPT backend
/// ("not supported when using Codex with a ChatGPT account"); 0.170 (upgraded 2026-11-18) works.
pub fn default_codex_binary() -> PathBuf {
    if let Some(v) = std::env::var_os("XIAODAI_CODEX_BIN").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    let installed = Path::new("/usr/local/bin/codex");
    if installed.exists() {
        return installed.to_path_buf();
    }
    let bundled = Path::new("/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex");
    if bundled.exists() {
        return bundled.to_path_buf();
    }
    if let Some(home) = std::env::var_os("HOME") {
        let node = PathBuf::from(home).join("working/codex-cli/node_modules/.bin/codex");
        if node.exists() {
            return node;
        }
    }
    PathBuf::from("codex")
}

/// `-c` overrides for the core's own codex child (before the model catalog): the lean set, then
/// the Grok Bot MCP server when delegation is enabled. ~/.codex/config.toml is never modified.
pub fn child_overrides(cfg: &CodexConfig) -> Vec<String> {
    let mut args = if cfg.lean { lean_overrides() } else { Vec::new() };
    if cfg.companion_tools {
        for setting in ["web_search=\"live\"","features.shell_tool=false","features.apply_patch_freeform=false"] {
            args.extend(["-c".into(),setting.into()]);
        }
    }
    args.extend(cfg.grok_bot.codex_overrides());
    args
}

/// `-c` overrides that switch off user MCP servers, plugins and apps for this child only.
/// Reads only `[mcp_servers.<name>]` header names from config.toml (no values).
pub fn lean_overrides() -> Vec<String> {
    let mut args = vec!["-c".into(), "features.plugins=false".into(), "-c".into(), "features.apps=false".into()];
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")));
    let Some(home) = home else { return args };
    let Ok(text) = std::fs::read_to_string(home.join("config.toml")) else { return args };
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("[mcp_servers.") else { continue };
        let name = if let Some(q) = rest.strip_prefix('"') {
            q.split('"').next().unwrap_or("").to_owned()
        } else {
            rest.split(['.', ']']).next().unwrap_or("").to_owned()
        };
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    for n in names {
        let key = if n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') { n } else { format!("\"{}\"", n.replace('"', "")) };
        args.push("-c".into());
        args.push(format!("mcp_servers.{key}.enabled=false"));
    }
    args
}

fn toml_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Write `<bin> debug models --bundled` to a temp file for `-c model_catalog_json=...`.
/// A static catalog stops the app-server from re-fetching the remote model list, which on this
/// network times out after 5 s and was being retried on model/list, thread/start and *every turn*.
async fn bundled_catalog(bin: &Path) -> Result<PathBuf, String> {
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        tokio::process::Command::new(bin)
            .args(["debug", "models", "--bundled"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "debug models --bundled timed out".to_string())?
    .map_err(|e| format!("debug models --bundled: {e}"))?;
    if !out.status.success() {
        return Err(format!("debug models --bundled exited with {}", out.status));
    }
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("bundled catalog is not JSON: {e}"))?;
    if v["models"].as_array().is_none_or(|a| a.is_empty()) {
        return Err("bundled catalog has no models".into());
    }
    let dir = std::env::temp_dir().join("xiaodai-core");
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let tag: String = bin.display().to_string().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let tag = &tag[tag.len().saturating_sub(60)..];
    let path = dir.join(format!("codex-models-{tag}.json"));
    let tmp = dir.join(format!(".codex-models-{tag}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, &out.stdout).map_err(|e| format!("write catalog: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("write catalog: {e}"))?;
    Ok(path)
}

impl CodexEngine {
    pub fn new(cfg: CodexConfig, workspace_root: &Path) -> Self {
        Self::build(cfg, workspace_root, None)
    }

    /// Same engine, but `connector` supplies the app-server streams (tests / custom transports).
    pub fn with_connector(cfg: CodexConfig, workspace_root: &Path, connector: Connector) -> Self {
        Self::build(cfg, workspace_root, Some(connector))
    }

    fn build(cfg: CodexConfig, root: &Path, connector: Option<Connector>) -> Self {
        Self {
            inner: Arc::new(Inner {
                policy: WorkspacePolicy::new(root).with_delegate(cfg.grok_bot.enabled.then_some(crate::config::GROK_BOT_MCP_NAME)),
                cfg,
                connector,
                state: tokio::sync::Mutex::new(State::default()),
                gate: tokio::sync::Mutex::new(()),
                active: Mutex::new(None),
                next_active: AtomicI64::new(1),
                next_steer: AtomicU64::new(1),
                apply_pause: Mutex::new(None),
                drained_ready: AtomicUsize::new(0),
                interrupt: Mutex::new(None),
                steer: Mutex::new(None),
                inputs: Mutex::new(InputStats::default()),
                probe: tokio::sync::Mutex::new(None),
                closed: std::sync::atomic::AtomicBool::new(false),
                instructions: std::sync::RwLock::new(None),
            }),
        }
    }

    /// Replace the developer instructions used by the next `thread/start` (persona reload).
    pub fn set_instructions(&self, text: String) {
        *self.inner.instructions.write().unwrap_or_else(|p| p.into_inner()) = Some(text);
    }

    fn developer_instructions(&self) -> String {
        let over = self.inner.instructions.read().unwrap_or_else(|p| p.into_inner()).clone();
        let base = over.unwrap_or_else(|| self.inner.cfg.instructions.clone());
        let extra = self.inner.cfg.grok_bot.instructions_text();
        if extra.is_empty() { base } else { format!("{}\n\n{}", base, extra) }
    }

    pub fn config(&self) -> &CodexConfig {
        &self.inner.cfg
    }

    pub fn workspace_root(&self) -> &Path {
        self.inner.policy.root()
    }

    /// "codex/<model>" for timings.
    pub fn label(&self) -> String {
        let m = self.inner.state.try_lock().ok().and_then(|s| s.model.clone()).unwrap_or_else(|| self.inner.cfg.model.clone());
        format!("codex/{m}")
    }

    /// Server-request decisions made so far on the current connection.
    pub fn audit(&self) -> Vec<String> {
        self.inner.state.try_lock().ok().and_then(|s| s.conn.as_ref().map(|c| c.audit.lock().unwrap().clone())).unwrap_or_default()
    }

    /// The conversation thread id (one thread for the whole conversation).
    pub fn thread_id(&self) -> Option<String> {
        self.inner.state.try_lock().ok().and_then(|s| s.thread.clone())
    }

    /// How many threads were started on the current/previous connections (1 = never rotated).
    pub fn threads_started(&self) -> u32 {
        self.inner.state.try_lock().map(|s| s.threads_started).unwrap_or(0)
    }

    /// True while a Codex turn is running on the thread.
    pub fn turn_active(&self) -> bool {
        self.inner.active.lock().unwrap().as_ref().is_some_and(|a| !a.done.is_cancelled())
    }

    pub fn last_interrupt(&self) -> Option<InterruptStats> {
        self.inner.interrupt.lock().unwrap().clone()
    }

    pub fn last_steer(&self) -> Option<SteerStats> {
        self.inner.steer.lock().unwrap().clone()
    }

    /// How many notifications the in-flight steer barrier is holding. Tests use this as the
    /// signal that the notification consumer ran before the ACK was released.
    pub fn steer_hold_buffered(&self) -> usize {
        let active = self.inner.active.lock().unwrap();
        let Some(act) = active.as_ref() else { return 0 };
        let n = match &*act.steer_hold.lock().unwrap() {
            Some(SteerHold::Armed { buffered, .. } | SteerHold::Sealing { buffered, .. }) => buffered.len(),
            _ => 0,
        };
        n
    }

    /// Pause `run_turn` after it drains a committed steer buffer, so a test can commit the next
    /// steer before the previous userMessage is applied. Production leaves this unset.
    pub fn pause_before_steer_apply(&self, enabled: bool) {
        *self.inner.apply_pause.lock().unwrap() = enabled.then(|| Arc::new(Notify::new()));
    }

    /// Events drained from a committed barrier and not yet applied, while the test pause is held.
    pub fn steer_apply_waiting(&self) -> usize {
        self.inner.drained_ready.load(Ordering::SeqCst)
    }

    pub fn release_steer_apply(&self) {
        // Taking the pause wakes the one waiter and disarms it, so the next committed
        // buffer is applied immediately. The waiter already holds its own `Arc`.
        if let Some(pause) = self.inner.apply_pause.lock().unwrap().take() {
            pause.notify_one();
        }
    }

    /// What reached the conversation thread: how many inputs, and whether the last one was
    /// the caller's delta or the full context.
    pub fn input_stats(&self) -> InputStats {
        self.inner.inputs.lock().unwrap().clone()
    }

    fn note_input(&self, delta: bool, chars: usize) {
        let mut s = self.inner.inputs.lock().unwrap();
        s.submitted += 1;
        s.start_rpc_ms = None;
        s.last_delta = delta;
        s.last_chars = chars;
    }

    /// Wait (poll) until the last interrupt saw its `turn/completed`, or timeout.
    pub async fn wait_interrupt_completed(&self, timeout: Duration) -> Option<InterruptStats> {
        let t = Instant::now();
        loop {
            let s = self.last_interrupt();
            if s.as_ref().is_some_and(|s| s.cancel_to_completed_ms.is_some()) || t.elapsed() > timeout {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Wait until no Codex turn is running (or timeout). Returns true if idle.
    pub async fn wait_idle(&self, timeout: Duration) -> bool {
        let t = Instant::now();
        while self.turn_active() {
            if t.elapsed() > timeout {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        true
    }

    /// Called synchronously by `Core::respond` before anything else: if a Codex turn is still
    /// producing output and the barge-in policy is `steer`, reserve it for this follow-up so that
    /// dropping/cancelling the previous `Turn` does not interrupt it before the steer lands.
    /// `token` is the follow-up's own cancel token. Returns true if a turn was claimed.
    pub fn claim_for_followup(&self, token: &CancellationToken) -> bool {
        if self.inner.cfg.barge_in != BargeIn::Steer {
            return false;
        }
        let g = self.inner.active.lock().unwrap();
        let Some(a) = g.as_ref() else { return false };
        if !a.live() {
            return false;
        }
        *a.claim.lock().unwrap() = Some(token.clone());
        a.changed.notify_one();
        true
    }

    /// Health probe: one tiny turn on a separate throwaway thread (created + primed on first use,
    /// so the conversation thread never sees probes). Respawns the child if it died (respecting
    /// `respawn_backoff_ms`). Returns ms from `turn/start` to the first visible text.
    pub async fn probe(&self, timeout: Duration) -> Result<u64, String> {
        let conn = self.ensure_ready().await?;
        let (model, effort) = {
            let st = self.inner.state.lock().await;
            (st.model.clone().unwrap_or_default(), st.effort.clone().unwrap_or_default())
        };
        let ident = Arc::as_ptr(&conn) as usize;
        let tid = {
            let mut p = self.inner.probe.lock().await;
            match p.as_ref() {
                Some((c, t)) if *c == ident => t.clone(),
                _ => {
                    let (t, _, _) = self.new_thread(&conn, &model, &effort, Some(CancellationToken::new())).await?;
                    *p = Some((ident, t.clone()));
                    t
                }
            }
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let act = Active::new(0, Sink::new(0,tx,cancel.clone()));
        let params = self.turn_params(&tid, PROBE_TEXT, &model, &effort);
        let t = Instant::now();
        let h = tokio::spawn(run_turn(conn, tid, params, act, timeout, None, None));
        let r = loop {
            match tokio::time::timeout_at(tokio::time::Instant::from_std(t + timeout), rx.recv()).await {
                Err(_) => break Err(format!("probe timed out after {} ms", timeout.as_millis())),
                Ok(None) => break Err("probe: turn ended without output".into()),
                Ok(Some((_, AttemptMsg::Token(s)))) if crate::splitter::has_visible(&s) => break Ok(t.elapsed().as_millis() as u64),
                Ok(Some((_, AttemptMsg::Failed(e)))) => break Err(e),
                Ok(Some((_, AttemptMsg::Finished))) => break Err("probe: empty answer".into()),
                Ok(Some(_)) => {}
            }
        };
        // Let the one-word answer finish on its own (an interrupt would cost codex a reconnect);
        // only stop it if it runs on.
        if tokio::time::timeout(Duration::from_secs(10), &mut Box::pin(h)).await.is_err() {
            cancel.cancel();
        }
        if r.is_err() {
            // A broken probe thread must not poison the next probe.
            *self.inner.probe.lock().await = None;
        }
        r
    }

    /// Spawn + initialize + account check + model/list + the conversation thread (primed). Idempotent.
    pub async fn warmup(&self) -> CodexWarmup {
        let r = self.ensure_ready().await;
        let st = self.inner.state.lock().await;
        let mut w = st.warmup.clone().unwrap_or_default();
        if let Err(e) = r {
            w.error = Some(e);
        }
        w
    }

    /// Stop the app-server child (owner shutting down). Running turns fail over as on a crash;
    /// nothing respawns it (turns, probes) until `reopen`.
    pub async fn shutdown(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        *self.inner.probe.lock().await = None;
        let mut st = self.inner.state.lock().await;
        if let Some(primer) = st.primer.take() { primer.cancel(); }
        st.conn = None;
        st.thread = None;
        st.thread_turns = 0;
    }

    /// Allow spawning again after `shutdown`.
    pub fn reopen(&self) {
        self.inner.closed.store(false, Ordering::SeqCst);
    }

    pub fn is_shut_down(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    async fn ensure_ready(&self) -> Result<Arc<RpcConn>, String> {
        if self.inner.closed.load(Ordering::SeqCst) {
            return Err("codex engine shut down".into());
        }
        let mut st = self.inner.state.lock().await;
        if let Some(c) = &st.conn {
            if c.is_alive() {
                return Ok(c.clone());
            }
            if let Some(primer) = st.primer.take() { primer.cancel(); }
            st.conn = None;
            st.thread = None;
            st.last_failure = Some((Instant::now(), "codex app-server exited".into()));
        }
        if let Some((t, e)) = &st.last_failure {
            if t.elapsed() < Duration::from_millis(self.inner.cfg.respawn_backoff_ms) {
                return Err(format!("codex unhealthy: {e}"));
            }
        }
        let mut w = CodexWarmup::default();
        let r = self.init(&mut st, &mut w).await;
        match r {
            Ok(c) => {
                st.last_failure = None;
                st.warmup = Some(w);
                Ok(c)
            }
            Err(e) => {
                w.error = Some(e.clone());
                st.warmup = Some(w);
                st.conn = None;
                st.thread = None;
                st.last_failure = Some((Instant::now(), e.clone()));
                Err(e)
            }
        }
    }

    async fn connect(&self, w: &mut CodexWarmup) -> Result<RpcConn, String> {
        if let Some(f) = &self.inner.connector {
            w.binary = "<connector>".into();
            w.catalog = "n/a (connector)".into();
            let (r, wr) = f()?;
            return Ok(RpcConn::from_io(r, wr, self.inner.policy.clone()));
        }
        let cfg = &self.inner.cfg;
        let bin = cfg.binary.clone().unwrap_or_else(default_codex_binary);
        w.binary = bin.display().to_string();
        let mut args = child_overrides(cfg);
        let catalog = match &cfg.model_catalog_json {
            Some(p) => Ok(p.clone()),
            None if cfg.static_model_catalog => bundled_catalog(&bin).await,
            None => Err("disabled".into()),
        };
        match catalog {
            Ok(p) => {
                w.catalog = format!("static {}", p.display());
                args.push("-c".into());
                args.push(format!("model_catalog_json={}", toml_string(&p.display().to_string())));
            }
            Err(e) => w.catalog = format!("remote (static catalog: {e})"),
        }
        RpcConn::spawn(&bin, &args, self.inner.policy.clone())
    }

    async fn init(&self, st: &mut State, w: &mut CodexWarmup) -> Result<Arc<RpcConn>, String> {
        let cfg = &self.inner.cfg;
        let rt = Duration::from_millis(cfg.request_timeout_ms);
        let t0 = Instant::now();
        let conn = Arc::new(self.connect(w).await?);
        let init = conn
            .request(
                "initialize",
                json!({ "clientInfo": { "name": "xiaodai_core", "title": "Xiaodai Core", "version": env!("CARGO_PKG_VERSION") },
                        "capabilities": { "experimentalApi": true } }),
                rt,
            )
            .await?;
        conn.notify("initialized", json!({}));
        w.spawn_to_initialized_ms = ms_since(t0);
        w.user_agent = init["userAgent"].as_str().unwrap_or("").to_owned();

        let t = Instant::now();
        let acc = conn.request("account/read", json!({}), rt).await?;
        w.account_read_ms = ms_since(t);
        if acc["account"].is_null() {
            if acc["requiresOpenaiAuth"].as_bool().unwrap_or(true) {
                return Err("codex is not logged in (run `codex login` once)".into());
            }
            w.account = "none required".into();
        } else {
            w.account = format!("{} {}", acc["account"]["type"].as_str().unwrap_or("?"), acc["account"]["planType"].as_str().unwrap_or("")).trim().to_owned();
        }

        let t = Instant::now();
        let mut models = Vec::new();
        let mut cursor = Value::Null;
        for _ in 0..10 {
            let r = conn.request("model/list", json!({ "includeHidden": true, "cursor": cursor }), rt).await?;
            for m in r["data"].as_array().cloned().unwrap_or_default() {
                models.push(ModelInfo {
                    id: m["id"].as_str().unwrap_or("").to_owned(),
                    display_name: m["displayName"].as_str().unwrap_or("").to_owned(),
                    efforts: m["supportedReasoningEfforts"].as_array().map(|a| a.iter().filter_map(|e| e["reasoningEffort"].as_str().map(str::to_owned)).collect()).unwrap_or_default(),
                    default_effort: m["defaultReasoningEffort"].as_str().unwrap_or("").to_owned(),
                });
            }
            cursor = r["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        w.model_list_ms = ms_since(t);
        w.models = models.clone();
        let want = norm_model(&cfg.model);
        let Some(m) = models.iter().find(|m| norm_model(&m.id) == want || norm_model(&m.display_name) == want) else {
            let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
            return Err(format!("model '{}' not found in model/list; available: {}", cfg.model, ids.join(", ")));
        };
        let effort = match &cfg.effort {
            Some(e) if m.efforts.iter().any(|x| x == e) => e.clone(),
            Some(e) => return Err(format!("effort '{e}' not supported by {}; supported: {}", m.id, m.efforts.join(", "))),
            None => m.efforts.iter().min_by_key(|e| EFFORT_RANK.iter().position(|r| r == e).unwrap_or(99)).cloned().unwrap_or_else(|| m.default_effort.clone()),
        };
        w.model = Some(m.id.clone());
        w.effort = Some(effort.clone());
        w.efforts = m.efforts.clone();
        st.model = Some(m.id.clone());
        st.effort = Some(effort.clone());

        let (tid, ts, prime) = self.new_thread(&conn, &m.id, &effort, cfg.prime_threads.then(CancellationToken::new)).await?;
        w.thread_start_ms = ts;
        w.prime_turn_ms = prime;
        st.thread = Some(tid);
        st.thread_turns = 0;
        st.threads_started += 1;
        st.conn = Some(conn.clone());
        w.total_ms = ms_since(t0);
        Ok(conn)
    }

    fn turn_params(&self, thread: &str, text: &str, model: &str, effort: &str) -> Value {
        let cfg = &self.inner.cfg;
        let root = self.inner.policy.root().display().to_string();
        let mut p = json!({
            "threadId": thread,
            "input": [{ "type": "text", "text": text }],
            "model": model,
            "effort": effort,
            "cwd": root,
            "approvalPolicy": "never",
            "sandboxPolicy": if cfg.companion_tools {json!({"type":"readOnly","networkAccess":cfg.network_access})} else {json!({ "type": "workspaceWrite", "writableRoots": [root], "networkAccess": cfg.network_access })},
        });
        if let Some(t) = &cfg.service_tier {
            p["serviceTier"] = json!(t);
        }
        p
    }

    /// thread/start (+ optional priming turn). Returns (thread id, thread/start ms, prime ms).
    async fn new_thread(&self, conn: &Arc<RpcConn>, model: &str, effort: &str, prime: Option<CancellationToken>) -> Result<(String, f64, Option<f64>), String> {
        let cfg = &self.inner.cfg;
        let rt = Duration::from_millis(cfg.request_timeout_ms);
        let root = self.inner.policy.root().display().to_string();
        let mut p = json!({
            "cwd": root,
            "sandbox": if cfg.companion_tools {"read-only"}else{"workspace-write"},
            "approvalPolicy": "never",
            "ephemeral": true,
            "model": model,
            "developerInstructions": self.developer_instructions(),
        });
        if !cfg.dynamic_tools.is_empty(){p["dynamicTools"]=json!(cfg.dynamic_tools);}
        if let Some(t) = &cfg.service_tier {
            p["serviceTier"] = json!(t);
        }
        let t = Instant::now();
        let r = conn.request("thread/start", p, rt).await?;
        let tid = r["thread"]["id"].as_str().ok_or("thread/start: no thread id")?.to_owned();
        let ts = ms_since(t);
        let mut prime_ms = None;
        if let Some(cancel) = prime {
            if cancel.is_cancelled() { return Err("priming cancelled".into()); }
            let t = Instant::now();
            let (tx, mut rx) = mpsc::unbounded_channel();
            let act = Active::new(0, Sink::new(0,tx,cancel));
            let params = self.turn_params(&tid, "你好", model, effort);
            run_turn(conn.clone(), tid.clone(), params, act, Duration::from_millis(cfg.turn_timeout_ms), None, None).await;
            while let Ok((_, m)) = rx.try_recv() {
                if let AttemptMsg::Failed(e) = m {
                    return Err(format!("priming turn: {e}"));
                }
            }
            prime_ms = Some(ms_since(t));
        }
        Ok((tid, ts, prime_ms))
    }

    /// Forget the conversation thread, e.g. because the caller deleted context it had sent or a
    /// new conversation day began. The next turn starts on a new thread. With `prime`, and a live
    /// app-server, a primed thread is prepared now in the background (same cost as warmup's).
    /// The probe thread is unaffected.
    pub async fn reset_thread(&self, prime: bool) {
        let mut st = self.inner.state.lock().await;
        self.reset_locked(&mut st, prime);
    }

    /// Best effort only. Session teardown must never wait for RPC or inference.
    pub fn retire_idle_thread(&self) -> bool {
        let Ok(mut st) = self.inner.state.try_lock() else { return false };
        if self.is_shut_down() || self.turn_active() || st.thread_turns == 0 { return false; }
        self.reset_locked(&mut st, self.inner.cfg.prime_threads);
        true
    }

    fn reset_locked(&self, st: &mut State, prime: bool) {
        if let Some(old) = st.primer.take() { old.cancel(); }
        st.thread = None;
        st.thread_turns = 0;
        if !prime || self.is_shut_down() { return; }
        let Some(conn) = st.conn.clone().filter(|c| c.is_alive()) else { return };
        let model = st.model.clone().unwrap_or_default();
        let effort = st.effort.clone().unwrap_or_default();
        let cancel = CancellationToken::new();
        st.primer = Some(cancel.clone());
        let me = self.clone();
        tokio::spawn(async move {
            // Never hold the state mutex across a speculative turn. A real
            // turn may take over immediately, even if the provider is stuck.
            if cancel.is_cancelled() { return; }
            let result = me.new_thread(&conn, &model, &effort, Some(cancel.clone())).await;
            let mut st = me.inner.state.lock().await;
            if cancel.is_cancelled() || me.is_shut_down() || st.thread.is_some()
                || !st.conn.as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn) && c.is_alive()) {
                return;
            }
            st.primer = None;
            if let Ok((id, _, _)) = result {
                st.thread = Some(id);
                st.threads_started += 1;
            }
        });
    }

    /// The conversation thread for the next turn (rotates only if `max_turns_per_thread` > 0).
    async fn thread_for_turn(&self, conn: &Arc<RpcConn>) -> Result<(String, String, String, bool), String> {
        let mut st = self.inner.state.lock().await;
        let (m, e) = (st.model.clone().unwrap_or_default(), st.effort.clone().unwrap_or_default());
        if let Some(primer) = st.primer.take() { primer.cancel(); }
        let max = self.inner.cfg.max_turns_per_thread;
        if st.thread.is_none() || (max > 0 && st.thread_turns >= max) {
            let (id, _, _) = self.new_thread(conn, &m, &e, None).await?;
            st.thread = Some(id);
            st.thread_turns = 0;
            st.threads_started += 1;
        }
        // A primed or brand-new thread has not seen any caller context yet.
        let fresh = st.thread_turns == 0;
        st.thread_turns += 1;
        Ok((st.thread.clone().unwrap_or_default(), m, e, fresh))
    }

    /// `turn/steer` into the active turn; on success the turn's output is handed to this caller.
    ///
    /// The barrier is installed before the request is written. Notifications that arrive before
    /// the ACK is applied stay in that barrier. Success commits the sink swap and then releases
    /// the buffered events to the new owner. Rejection, timeout, cancellation, or a turn that
    /// already finished withdraws the barrier and drops the steer's early output.
    #[allow(clippy::too_many_arguments)]
    async fn steer(&self, conn: &Arc<RpcConn>, a: &Active, tid: &str, turn_id: &str, text: &str, cancel: &CancellationToken, idx: usize, tx: &mpsc::UnboundedSender<(usize, AttemptMsg)>) -> bool {
        let mut stats = SteerStats { turn_id: turn_id.to_owned(), ..Default::default() };
        if !hold_slot_clear(a, cancel).await {
            stats.error = Some("steer handoff was not ready".into());
            *self.inner.steer.lock().unwrap() = Some(stats);
            return false;
        }
        let id = self.inner.next_steer.fetch_add(1, Ordering::SeqCst);
        {
            let mut slot = a.steer_hold.lock().unwrap();
            *slot = Some(SteerHold::Armed { id, buffered: VecDeque::new(), overflow: false });
        }
        a.changed.notify_one();
        let p = json!({ "threadId": tid, "expectedTurnId": turn_id, "input": [{ "type": "text", "text": text }] });
        let t = Instant::now();
        let r = conn.request("turn/steer", p, Duration::from_millis(self.inner.cfg.request_timeout_ms)).await;
        stats.ack_ms = ms_since(t);
        // Keep buffering while the sink swap is decided, so a notification cannot land on the old
        // owner in the gap between taking the barrier and publishing to the new one.
        {
            let mut slot = a.steer_hold.lock().unwrap();
            match slot.take() {
                Some(SteerHold::Armed { id: hid, buffered, overflow }) if hid == id => {
                    *slot = Some(SteerHold::Sealing { id, buffered, overflow });
                }
                other => { *slot = other; }
            }
        }
        let ok = match r {
            Ok(_) => {
                let mut sink = a.sink.lock().unwrap();
                let mut slot = a.steer_hold.lock().unwrap();
                let held = match slot.take() {
                    Some(SteerHold::Sealing { id: hid, buffered, overflow }) if hid == id => Some((buffered, overflow)),
                    other => { *slot = other; None }
                };
                let Some((buffered, overflow)) = held else {
                    stats.error = Some("steer handoff lost its barrier".into());
                    drop(slot);
                    drop(sink);
                    *self.inner.steer.lock().unwrap() = Some(stats);
                    return false;
                };
                let sealed = a.finishing.load(Ordering::SeqCst) || a.done.is_cancelled() || a.interrupt.is_cancelled()
                    || cancel.is_cancelled() || buffer_sealed_without_steer(&buffered);
                if sealed {
                    let (replay, suppress_after) = withdraw_buffer(buffered);
                    *slot = Some(SteerHold::Dropped { replay, suppress_after });
                    stats.error = Some("turn finished before the steer was applied".into());
                    drop(slot);
                    drop(sink);
                    a.changed.notify_one();
                    false
                } else {
                    *a.steer_sent_at.lock().unwrap() = Some(t);
                    a.steer_epoch.store(id, Ordering::SeqCst);
                    a.steer_pending.store(true, Ordering::SeqCst);
                    a.steer_suppress.store(false, Ordering::SeqCst);
                    *slot = Some(SteerHold::Ready { id, buffered, overflow });
                    let old = std::mem::replace(&mut *sink, Sink::new(idx,tx.clone(),cancel.clone()));
                    *a.claim.lock().unwrap() = None;
                    drop(slot);
                    drop(sink);
                    a.changed.notify_one();
                    old.send(AttemptMsg::Superseded);
                    stats.ok = true;
                    true
                }
            }
            Err(e) => {
                let buffered = {
                    let mut slot = a.steer_hold.lock().unwrap();
                    match slot.take() {
                        Some(SteerHold::Sealing { id: hid, buffered, .. }) if hid == id => buffered,
                        Some(SteerHold::Armed { id: hid, buffered, .. }) if hid == id => buffered,
                        other => { *slot = other; VecDeque::new() }
                    }
                };
                let (replay, suppress_after) = withdraw_buffer(buffered);
                *a.steer_hold.lock().unwrap() = Some(SteerHold::Dropped { replay, suppress_after });
                a.steer_pending.store(false, Ordering::SeqCst);
                a.changed.notify_one();
                stats.error = Some(e);
                false
            }
        };
        *self.inner.steer.lock().unwrap() = Some(stats);
        ok
    }

    /// One user utterance. Steers into a running turn (policy `steer`), or interrupts it (policy
    /// `interrupt`) and starts a new turn on the same thread. Sends Token/Reasoning, then
    /// Finished/Failed (unless cancelled) or Superseded (a later utterance took over).
    async fn turn(&self, input: TurnText, cancel: CancellationToken, idx: usize, tx: mpsc::UnboundedSender<(usize, AttemptMsg)>, allow_steer: bool) {
        let mut gate = self.inner.gate.lock().await;
        let conn = match self.ensure_ready().await {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send((idx, AttemptMsg::Failed(e)));
                return;
            }
        };
        let prev = self.inner.active.lock().unwrap().clone();
        if let Some(a) = prev {
            if a.live() {
                let tid = self.thread_id().unwrap_or_default();
                match (self.inner.cfg.barge_in, a.turn_id.clone()) {
                    (BargeIn::Steer, Some(turn_id)) if allow_steer && !cancel.is_cancelled() => {
                        // A steer joins a running turn, so the thread already holds the context.
                        let text = input.delta.as_deref().unwrap_or(&input.full);
                        if self.steer(&conn, &a, &tid, &turn_id, text, &cancel, idx, &tx).await {
                            self.note_input(input.delta.is_some(), text.chars().count());
                            drop(gate);
                            a.done.cancelled().await;
                            if !a.steer_unanswered.load(Ordering::SeqCst) {
                                return;
                            }
                            // The turn ended before it consumed the steer: answer it in a new turn.
                            gate = self.inner.gate.lock().await;
                        }
                    }
                    _ => {
                        // Interrupt policy: the previous caller is told it was superseded, then the turn stops.
                        a.sink.lock().unwrap().send(AttemptMsg::Superseded);
                        a.interrupt.cancel();
                    }
                }
            }
            // Never start a turn while the previous one is still winding down (single thread).
            let _ = tokio::time::timeout(Duration::from_secs(15), a.done.cancelled()).await;
        }
        if cancel.is_cancelled() {
            return;
        }
        let (tid, model, effort, fresh) = match self.thread_for_turn(&conn).await {
            Ok(x) => x,
            Err(e) => {
                let _ = tx.send((idx, AttemptMsg::Failed(e)));
                return;
            }
        };
        let id = self.inner.next_active.fetch_add(1, Ordering::SeqCst);
        let act = Active::new(id, Sink::new(idx,tx,cancel));
        *self.inner.active.lock().unwrap() = Some(act.clone());
        let text = match &input.delta {
            Some(delta) if !fresh => delta,
            _ => &input.full,
        };
        self.note_input(!fresh && input.delta.is_some(), text.chars().count());
        let params = self.turn_params(&tid, text, &model, &effort);
        let (started_tx, started_rx) = oneshot::channel::<Result<(), String>>();
        let timeout = Duration::from_millis(self.inner.cfg.turn_timeout_ms);
        let h = tokio::spawn(run_turn(conn, tid, params, act, timeout, Some(self.inner.clone()), Some(started_tx)));
        // Hold the gate until the turn id is known, so a follow-up can always steer it.
        if let Ok(Err(e)) = started_rx.await {
            if e.contains("thread") {
                // e.g. thread not found / not loaded: start a fresh thread next time.
                self.inner.state.lock().await.thread = None;
            }
        }
        drop(gate);
        let _ = h.await;
    }
}

async fn run_turn(
    conn: Arc<RpcConn>,
    tid: String,
    params: Value,
    mut act: Active,
    timeout: Duration,
    inner: Option<Arc<Inner>>,
    started: Option<oneshot::Sender<Result<(), String>>>,
) {
    let rt = Duration::from_secs(30);
    let mut rx = conn.subscribe(&tid);
    let mut buffered: Vec<Value> = Vec::new();
    let finish = |act: &Active| {
        conn.unsubscribe(&tid);
        if let Some(i) = &inner {
            i.clear_active(act.id);
        }
        act.done.cancel();
    };
    let rpc_started = std::time::Instant::now();
    let start = conn.request("turn/start", params, rt);
    tokio::pin!(start);
    let turn_id = loop {
        tokio::select! {
            r = &mut start => match r.and_then(|v| v["turn"]["id"].as_str().map(str::to_owned).ok_or_else(|| "turn/start: no turn id".to_string())) {
                Ok(id) => break id,
                Err(e) => {
                    act.sink.lock().unwrap().send(AttemptMsg::Failed(e.clone()));
                    finish(&act);
                    if let Some(s) = started { let _ = s.send(Err(e)); }
                    return;
                }
            },
            Some(n) = rx.recv() => {
                if buffered.len()>=MAX_RPC_NOTIFICATIONS {
                    let error="codex start notification budget exceeded".to_string();
                    *conn.failure.lock().unwrap()=Some("codex start notification budget exceeded");
                    conn.closed.cancel();
                    act.sink.lock().unwrap().send(AttemptMsg::Failed(error.clone()));
                    finish(&act);
                    if let Some(s)=started {let _=s.send(Err(error));}
                    return;
                }
                buffered.push(n);
            },
        }
    };
    act.turn_id = Some(turn_id.clone());
    if let Some(i) = &inner {
        if let Some(a) = i.active.lock().unwrap().as_mut() {
            if a.id == act.id {
                a.turn_id = Some(turn_id.clone());
                i.inputs.lock().unwrap().start_rpc_ms=Some(rpc_started.elapsed().as_millis() as u64);
            }
        }
    }
    if let Some(s) = started {
        let _ = s.send(Ok(()));
    }

    let deadline = tokio::time::sleep(timeout);
    tokio::pin!(deadline);
    let mut cancelled_at: Option<Instant> = None;
    let mut last_error: Option<String> = None;
    let mut stats = InterruptStats { turn_id: turn_id.clone(), ..Default::default() };
    let mut pending: VecDeque<(u64, Value)> = buffered.into_iter().map(|v| (0, v)).collect();
    // A withdrawn steer replays its pre-steer prefix before later output is suppressed.
    let mut prefix_left: usize = 0;
    let mut suppress_later = false;
    // While set, committed steer events stay queued so a test can commit the next steer first.
    // The socket is still read, so that next steer's early notifications can enter its barrier.
    let mut apply_hold: Option<Arc<Notify>> = None;
    // item/completed carries the authoritative accumulated agent text. Keep
    // observed deltas per item so a final-only reply or missing final delta is
    // recoverable without speaking an already streamed prefix twice. None
    // retires a pre-steer item; a subsequent visible delta may reopen it at
    // its observed byte offset, so only a proven continuous suffix is spoken.
    let mut agent_text: HashMap<String, (String, Option<usize>)> = HashMap::new();
    let mut host_tool_calls=0usize;

    let send_interrupt = |conn: &Arc<RpcConn>| {
        let c = conn.clone();
        let p = json!({ "threadId": tid, "turnId": turn_id });
        tokio::spawn(async move {
            let _ = c.request("turn/interrupt", p, Duration::from_secs(10)).await;
        });
    };

    loop {
        if pending.is_empty() {
            match take_hold(&act) {
                HoldTake::Events { events, suppress_after } => {
                    let n = events.len();
                    if suppress_after {
                        prefix_left = n;
                        suppress_later = true;
                    }
                    let pause = inner.as_ref().and_then(|i| i.apply_pause.lock().unwrap().clone());
                    let held = pause.is_some() && events.iter().any(|(epoch, _)| *epoch != 0);
                    pending.extend(events);
                    if held {
                        if let Some(i) = &inner { i.drained_ready.store(n, Ordering::SeqCst); }
                        apply_hold = pause;
                    }
                }
                HoldTake::Overflow => {
                    let sink = act.sink.lock().unwrap();
                    sink.send(AttemptMsg::Failed("steer handoff exceeded its buffer".into()));
                    act.finishing.store(true, Ordering::SeqCst);
                    send_interrupt(&conn);
                    break;
                }
                HoldTake::Buffering | HoldTake::Idle => {}
            }
        }
        let cur_cancel = act.effective_cancel();
        let buffering = hold_is_buffering(&act.steer_hold.lock().unwrap());
        if let Some(pause) = apply_hold.clone() {
            tokio::select! {
                biased;
                _ = pause.notified() => {
                    apply_hold = None;
                    if let Some(i) = &inner { i.drained_ready.store(0, Ordering::SeqCst); }
                    continue;
                }
                _ = cur_cancel.cancelled(), if cancelled_at.is_none() => {
                    apply_hold = None;
                    continue;
                }
                _ = act.interrupt.cancelled(), if cancelled_at.is_none() => {
                    apply_hold = None;
                    continue;
                }
                _ = act.changed.notified() => continue,
                n = rx.recv() => {
                    if let Some(n) = n {
                        if let Err(v) = push_buffered(&act, n) { pending.push_back((0, v)); }
                    } else {
                        let sink = act.sink.lock().unwrap();
                        if cancelled_at.is_none() { sink.send(AttemptMsg::Failed(conn.failure_text().into())); }
                        act.finishing.store(true, Ordering::SeqCst);
                        break;
                    }
                    continue;
                }
                _ = &mut deadline => {
                    let sink = act.sink.lock().unwrap();
                    if cancelled_at.is_none() {
                        send_interrupt(&conn);
                        sink.send(AttemptMsg::Failed(format!("codex turn timed out after {} ms", timeout.as_millis())));
                    }
                    act.finishing.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
        let msg = if let Some(m) = pending.pop_front() {
            if prefix_left > 0 {
                prefix_left -= 1;
            } else if suppress_later {
                act.steer_suppress.store(true, Ordering::SeqCst);
                suppress_later = false;
            }
            Some(m)
        } else if buffering {
            tokio::select! {
                biased;
                _ = cur_cancel.cancelled(), if cancelled_at.is_none() => None,
                _ = act.interrupt.cancelled(), if cancelled_at.is_none() => None,
                _ = act.changed.notified() => continue,
                n = rx.recv() => match n {
                    Some(n) => {
                        if let Err(v) = push_buffered(&act, n) { pending.push_back((0, v)); }
                        continue;
                    }
                    None => {
                        let sink = act.sink.lock().unwrap();
                        if cancelled_at.is_none() { sink.send(AttemptMsg::Failed(conn.failure_text().into())); }
                        act.finishing.store(true, Ordering::SeqCst);
                        break;
                    }
                },
                _ = &mut deadline => {
                    let sink = act.sink.lock().unwrap();
                    if cancelled_at.is_none() {
                        send_interrupt(&conn);
                        sink.send(AttemptMsg::Failed(format!("codex turn timed out after {} ms", timeout.as_millis())));
                    }
                    act.finishing.store(true, Ordering::SeqCst);
                    break;
                }
            }
        } else {
            tokio::select! {
                biased;
                _ = cur_cancel.cancelled(), if cancelled_at.is_none() => None,
                _ = act.interrupt.cancelled(), if cancelled_at.is_none() => None,
                _ = act.changed.notified() => continue,
                n = rx.recv() => match n {
                    Some(n) => Some((0, n)),
                    None => {
                        let sink = act.sink.lock().unwrap();
                        if cancelled_at.is_none() { sink.send(AttemptMsg::Failed(conn.failure_text().into())); }
                        act.finishing.store(true, Ordering::SeqCst);
                        break;
                    }
                },
                _ = &mut deadline => {
                    let sink = act.sink.lock().unwrap();
                    if cancelled_at.is_none() {
                        send_interrupt(&conn);
                        sink.send(AttemptMsg::Failed(format!("codex turn timed out after {} ms", timeout.as_millis())));
                    }
                    act.finishing.store(true, Ordering::SeqCst);
                    break;
                }
            }
        };
        let Some((event_epoch, v)) = msg else {
            // A stale token (the turn was claimed / handed over meanwhile) is not a cancel.
            if !act.interrupt.is_cancelled() && !act.effective_cancel().is_cancelled() {
                continue;
            }
            // Cancelled (caller, claimer, or engine barge-in): interrupt upstream.
            let t = Instant::now();
            cancelled_at = Some(t);
            send_interrupt(&conn);
            stats.cancel_to_interrupt_sent_ms = ms_since(t);
            if let Some(s) = &inner { *s.interrupt.lock().unwrap() = Some(stats.clone()); }
            // Give the server a bounded time to confirm.
            deadline.as_mut().reset(tokio::time::Instant::now() + Duration::from_secs(10));
            continue;
        };
        let method = v["method"].as_str().unwrap_or("");
        // turn/completed uses params.turn.id, unlike item notifications. A
        // late terminal from an interrupted turn on this thread must not end
        // the next question (nor a terminal with no identifiable turn).
        let notification_turn = v["params"]["turnId"].as_str().or_else(|| v["params"]["turn"]["id"].as_str());
        if method=="item/tool/call" {
            host_tool_calls+=1;
            let request=crate::tools::ToolRequest::new(&v["params"],v["id"].clone(),conn.out.clone(),act.effective_cancel());
            let supported=inner.as_ref().is_some_and(|i|i.cfg.dynamic_tools.iter().any(|t|t["name"].as_str()==Some(request.name.as_str())));
            let sink=act.sink.lock().unwrap();
            if notification_turn!=Some(turn_id.as_str()) || !output_visible(&act,cancelled_at.is_none()&&!act.interrupt.is_cancelled()&&!sink.cancel.is_cancelled())
                || !supported || host_tool_calls>16 || request.arguments.to_string().len()>4096 {
                request.respond(json!({"stage":"unavailable","code":"stale_or_unsupported_tool"}),false);
            } else {sink.send(AttemptMsg::Tool(request));}
            continue;
        }
        if notification_turn.is_some_and(|t| t != turn_id)
            || (method == "turn/completed" && v["params"]["turn"]["id"].as_str() != Some(turn_id.as_str())) {
            continue;
        }
        // Do not call effective_cancel while holding sink (it also takes that
        // lock). State advancement and publication must use the same owner.
        let sink = act.sink.lock().unwrap();
        let live = cancelled_at.is_none() && !act.interrupt.is_cancelled() && !sink.cancel.is_cancelled();
        if matches!(method,"item/started"|"item/completed") && v["params"]["item"]["type"]=="webSearch"
            && notification_turn==Some(turn_id.as_str()) && output_visible(&act,live) {
            let item=&v["params"]["item"];
            let evidence=json!({"tool":"web_search","phase":if method=="item/started"{"started"}else{"completed"},
                "id":item["id"],"action":item["action"],"query":item["query"]});
            if evidence.to_string().len()<=8192 {sink.send(AttemptMsg::ToolEvidence(evidence));}
        }
        match method {
            "item/started" => {
                if v["params"]["item"]["type"] == "userMessage" && user_message_clears_pending(
                    act.steer_pending.load(Ordering::SeqCst), act.steer_epoch.load(Ordering::SeqCst), event_epoch,
                ) {
                    // The steer input is now part of the turn; what follows answers it.
                    for (_, recover) in agent_text.values_mut() { *recover = None; }
                    act.steer_pending.store(false, Ordering::SeqCst);
                }
                if v["params"]["item"]["type"] == "agentMessage" {
                    if let Some(id) = v["params"]["item"]["id"].as_str() {
                        agent_text.entry(id.to_owned()).or_insert_with(|| (String::new(),
                            (output_visible(&act, live)).then_some(0)));
                    }
                }
            }
            "item/agentMessage/delta" => {
                let visible = output_visible(&act, live);
                if let (Some(id), Some(d)) = (v["params"]["itemId"].as_str(), v["params"]["delta"].as_str()) {
                    let (seen, recover) = agent_text.entry(id.to_owned()).or_insert_with(|| (String::new(), None));
                    if visible && !d.is_empty() && recover.is_none() { *recover = Some(seen.len()); }
                    seen.push_str(d);
                }
                if visible {
                    if let Some(d) = v["params"]["delta"].as_str() {
                        if let Some(i) = &inner {
                            if let Some(t0) = *act.steer_sent_at.lock().unwrap() {
                                let mut s = i.steer.lock().unwrap();
                                if let Some(s) = s.as_mut().filter(|s| s.turn_id == turn_id && s.first_token_ms.is_none()) {
                                    s.first_token_ms = Some(ms_since(t0));
                                }
                            }
                        }
                        sink.send(AttemptMsg::Token(d.to_owned()));
                    }
                }
            }
            "item/completed" => {
                let item = &v["params"]["item"];
                if item["type"] == "agentMessage" {
                    if let (Some(id), Some(text)) = (item["id"].as_str(), item["text"].as_str()) {
                        let visible = output_visible(&act, live);
                        let (seen, recover) = agent_text.entry(id.to_owned()).or_insert_with(|| (String::new(), visible.then_some(0)));
                        if !visible { *recover = None; }
                        let Some(offset) = *recover else {
                            // Remember an old authoritative snapshot only as
                            // context; never replay it after ownership changed.
                            if text.starts_with(seen.as_str()) { *seen = text.to_owned(); }
                            continue;
                        };
                        if let Some(tail) = text.strip_prefix(seen.as_str()) {
                            if !tail.is_empty() { sink.send(AttemptMsg::Token(tail.to_owned())); }
                            *seen = text.to_owned();
                        } else if offset > 0 && seen[..offset].starts_with(text) {
                            // A repeated pre-steer snapshot may arrive after
                            // the first new delta of this same accumulated item.
                            continue;
                        } else {
                            // Already spoken text cannot be revised in place.
                            sink.send(AttemptMsg::Failed("codex completed text disagrees with streamed text".into()));
                            act.finishing.store(true, Ordering::SeqCst);
                            send_interrupt(&conn);
                            break;
                        }
                    }
                }
            }
            "item/reasoning/textDelta" | "item/reasoning/summaryTextDelta" => {
                if output_visible(&act, live) {
                    let n = v["params"]["delta"].as_str().map(|s| s.chars().count()).unwrap_or(0);
                    sink.send(AttemptMsg::Reasoning(n));
                }
            }
            "error" => {
                if !v["params"]["willRetry"].as_bool().unwrap_or(false) {
                    last_error = v["params"]["error"]["message"].as_str().map(str::to_owned);
                }
            }
            "turn/completed" => {
                // A steer cannot claim the sink between this terminal and
                // cleanup. done must remain after unsubscribe, otherwise the
                // next turn may subscribe before this one removes its route.
                let turn = &v["params"]["turn"];
                let status = turn["status"].as_str().unwrap_or("?").to_owned();
                if let Some(c) = cancelled_at {
                    stats.cancel_to_completed_ms = Some(ms_since(c));
                    stats.final_status = Some(status);
                    if let Some(s) = &inner { *s.interrupt.lock().unwrap() = Some(stats.clone()); }
                    // Whoever owns the output now did not cancel (e.g. it steered just as the turn
                    // was being interrupted): end its attempt instead of leaving it waiting.
                    if !sink.cancel.is_cancelled() {
                        sink.send(AttemptMsg::Failed("codex turn was interrupted".into()));
                    }
                } else if act.steer_pending.load(Ordering::SeqCst) && status == "completed" {
                    // Accepted steer never consumed; `turn()` re-asks it as a new turn.
                    act.steer_unanswered.store(true, Ordering::SeqCst);
                } else {
                    let msg = match status.as_str() {
                        "completed" => AttemptMsg::Finished,
                        "failed" => AttemptMsg::Failed(format!(
                            "codex turn failed: {}",
                            turn["error"]["message"].as_str().map(str::to_owned).or(last_error.clone()).unwrap_or_else(|| "unknown error".into())
                        )),
                        other => AttemptMsg::Failed(format!("codex turn ended: {other}")),
                    };
                    sink.send(msg);
                }
                act.finishing.store(true, Ordering::SeqCst);
                break;
            }
            _ => {}
        }
    }
    finish(&act);
}

/// Attempt wrapper for the core: returns as soon as `cancel` fires (the turn task keeps running
/// in the background just long enough to send `turn/interrupt` and see `turn/completed`).
/// One utterance for the conversation thread. `delta` is the caller's context for a thread
/// that already holds the earlier context; a new thread always receives `full`.
#[derive(Clone, Debug, Default)]
pub struct TurnText {
    pub full: String,
    pub delta: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct InputStats {
    pub submitted: u64,
    pub last_delta: bool,
    pub last_chars: usize,
    pub start_rpc_ms: Option<u64>,
}

pub(crate) async fn attempt(engine: CodexEngine, text: TurnText, cancel: CancellationToken, idx: usize, tx: mpsc::UnboundedSender<(usize, AttemptMsg)>, allow_steer: bool) {
    let (done_tx, done_rx) = oneshot::channel::<()>();
    let c = cancel.clone();
    tokio::spawn(async move {
        engine.turn(text, c, idx, tx, allow_steer).await;
        let _ = done_tx.send(());
    });
    tokio::select! {
        biased;
        _ = cancel.cancelled() => {}
        _ = done_rx => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pol() -> WorkspacePolicy {
        WorkspacePolicy::new(Path::new("/srv/小呆 Server"))
    }

    #[test]
    fn a_user_message_clears_only_its_own_steer() {
        assert!(user_message_clears_pending(true, 2, 2));
        assert!(user_message_clears_pending(true, 2, 0), "untagged event after commit belongs to the current steer");
        assert!(!user_message_clears_pending(true, 2, 1), "an older steer notification must not clear the newer pending");
        assert!(!user_message_clears_pending(false, 2, 2));
        assert!(!user_message_clears_pending(true, 0, 0));
    }

    #[test]
    fn withdrawing_a_steer_keeps_the_prefix_and_the_terminal_only() {
        let mut buffered = VecDeque::new();
        buffered.push_back(json!({"method":"item/agentMessage/delta","params":{"delta":"旧"}}));
        buffered.push_back(json!({"method":"item/started","params":{"item":{"type":"userMessage","id":"u-steer"}}}));
        buffered.push_back(json!({"method":"item/agentMessage/delta","params":{"delta":"泄漏"}}));
        buffered.push_back(json!({"method":"turn/completed","params":{"turn":{"id":"tu-1","status":"completed"}}}));
        let (replay, suppress) = withdraw_buffer(buffered);
        assert!(suppress);
        assert_eq!(replay.len(), 2);
        assert_eq!(replay[0]["params"]["delta"], "旧");
        assert_eq!(replay[1]["method"], "turn/completed");
        assert!(buffer_sealed_without_steer(&replay));
    }

    #[test]
    fn elicitation_accepted_only_for_the_delegate_server() {
        let items = HashMap::new();
        let (r, _) = pol().handle("mcpServer/elicitation/request", &json!({"serverName":"xiaodai_grok_bot"}), &items);
        assert_eq!(r.unwrap()["action"], "decline", "no delegate configured");
        let p = pol().with_delegate(Some("xiaodai_grok_bot"));
        let (r, _) = p.handle("mcpServer/elicitation/request", &json!({"serverName":"xiaodai_grok_bot"}), &items);
        assert_eq!(r.unwrap()["action"], "accept");
        let (r, _) = p.handle("mcpServer/elicitation/request", &json!({"serverName":"other"}), &items);
        assert_eq!(r.unwrap()["action"], "decline");
    }

    #[test]
    fn inside_root_checks() {
        let p = pol();
        assert!(p.inside("/srv/小呆 Server/runtime/tmp/x", None));
        assert!(p.inside("runtime/tmp/x", None));
        assert!(!p.inside("/srv/小呆 Server/../etc/passwd", None));
        assert!(!p.inside("/srv/小呆 ServerX/a", None));
        assert!(!p.inside("../outside", None));
        assert!(!p.inside("/etc/hosts", None));
    }

    #[test]
    fn shell_words_respects_quotes() {
        assert_eq!(shell_words(r#"cat "/srv/小呆 Server/a b.txt" 'x y'"#), vec!["cat", "/srv/小呆 Server/a b.txt", "x y"]);
        assert_eq!(shell_words(r"ls a\ b; rm /x"), vec!["ls", "a b", "rm", "/x"]);
    }

    #[test]
    fn command_approval_policy() {
        let p = pol();
        let inside = "/srv/小呆 Server";
        assert!(p.command_ok(&json!("ls -la runtime"), Some(inside)));
        assert!(p.command_ok(&json!(r#"cat "/srv/小呆 Server/brain.json""#), Some(inside)));
        assert!(p.command_ok(&json!(["/bin/ls", "-la"]), Some(inside)));
        assert!(!p.command_ok(&json!("rm -rf /Users/jason/GitHub"), Some(inside)));
        assert!(!p.command_ok(&json!("cat ../../etc/passwd"), Some(inside)));
        assert!(!p.command_ok(&json!("ls"), Some("/tmp")));
        assert!(!p.command_ok(&json!("ls"), None));
        assert!(!p.command_ok(&json!("cp a --target=/etc"), Some(inside)));
    }

    #[test]
    fn server_request_answers() {
        let p = pol();
        let mut items = HashMap::new();
        items.insert("f1".to_string(), vec!["/srv/小呆 Server/runtime/tmp/a.txt".to_string()]);
        items.insert("f2".to_string(), vec!["/etc/hosts".to_string()]);
        let (r, _) = p.handle("item/fileChange/requestApproval", &json!({"itemId":"f1"}), &items);
        assert_eq!(r.unwrap()["decision"], "accept");
        let (r, _) = p.handle("item/fileChange/requestApproval", &json!({"itemId":"f2"}), &items);
        assert_eq!(r.unwrap()["decision"], "decline");
        let (r, _) = p.handle("item/fileChange/requestApproval", &json!({"itemId":"unknown"}), &items);
        assert_eq!(r.unwrap()["decision"], "decline");
        let (r, _) = p.handle("currentTime/read", &json!({"threadId":"t"}), &items);
        assert!(r.unwrap()["currentTimeAt"].as_u64().unwrap() > 1_700_000_000);
        let (r, _) = p.handle("account/chatgptAuthTokens/refresh", &json!({}), &items);
        assert_eq!(r.unwrap_err().0, -32601);
        let (r, _) = p.handle("item/permissions/requestApproval", &json!({"permissions":{"fileSystem":{"write":["/srv/小呆 Server/x"]}}}), &items);
        assert_eq!(r.unwrap()["permissions"]["fileSystem"]["write"][0], "/srv/小呆 Server/x");
        let (r, _) = p.handle("item/permissions/requestApproval", &json!({"permissions":{"fileSystem":{"write":["/"]}}}), &items);
        assert_eq!(r.unwrap()["permissions"], json!({}));
    }

    #[test]
    fn model_names_normalize() {
        assert_eq!(norm_model("GPT-6 Luna"), "gpt-6-luna");
        assert_eq!(norm_model("gpt-6-luna"), "gpt-6-luna");
        assert_ne!(norm_model("gpt-5.6-luna"), norm_model("gpt-6 luna"));
    }

    /// Framing: split writes, CRLF, blank lines, string ids from the server, and EOF handling.
    #[tokio::test]
    async fn cancelled_requests_release_their_pending_capacity() {
        let (client,server)=tokio::io::duplex(1024);
        let (cr,cw)=tokio::io::split(client);
        let conn=Arc::new(RpcConn::from_io(Box::pin(cr),Box::pin(cw),pol()));
        let (sr,_sw)=tokio::io::split(server);
        let mut lines=BufReader::new(sr).lines();
        for _ in 0..MAX_RPC_PENDING*2 {
            let rpc=Arc::clone(&conn);
            let task=tokio::spawn(async move {rpc.request("never/answer",json!({}),Duration::from_secs(60)).await});
            lines.next_line().await.unwrap().unwrap();
            assert_eq!(conn.pending.lock().unwrap().len(),1);
            task.abort();let _=task.await;
            assert!(conn.pending.lock().unwrap().is_empty());
        }
        assert!(conn.is_alive());
    }

    #[tokio::test]
    async fn notification_overflow_closes_the_stream_without_skipping_its_prefix() {
        let (client,server)=tokio::io::duplex(4096);
        let (cr,cw)=tokio::io::split(client);
        let conn=RpcConn::from_io(Box::pin(cr),Box::pin(cw),pol());
        let (_sr,mut sw)=tokio::io::split(server);
        let mut sub=conn.subscribe("flood");
        for index in 0..=MAX_RPC_NOTIFICATIONS {
            let line=json!({"method":"item/agentMessage/delta","params":{"threadId":"flood","delta":index.to_string()}}).to_string()+"\n";
            sw.write_all(line.as_bytes()).await.unwrap();
        }
        tokio::time::timeout(Duration::from_secs(1),conn.closed().cancelled()).await.unwrap();
        for index in 0..MAX_RPC_NOTIFICATIONS {assert_eq!(sub.recv().await.unwrap()["params"]["delta"],index.to_string());}
        assert!(sub.recv().await.is_none());
        assert_eq!(conn.failure_text(),"codex notification queue overflow");
        assert!(!conn.is_alive());
    }

    #[tokio::test]
    async fn rpc_line_and_outgoing_queues_have_finite_budgets() {
        let (client,mut server)=tokio::io::duplex(MAX_RPC_LINE+1);
        let (cr,cw)=tokio::io::split(client);
        let conn=RpcConn::from_io(Box::pin(cr),Box::pin(cw),pol());
        server.write_all(&vec![b'x';MAX_RPC_LINE+1]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(1),conn.closed().cancelled()).await.unwrap();
        assert_eq!(conn.failure_text(),"codex input line exceeds byte budget");

        let (client,_server)=tokio::io::duplex(64);
        let (cr,cw)=tokio::io::split(client);
        let conn=RpcConn::from_io(Box::pin(cr),Box::pin(cw),pol());
        for _ in 0..MAX_RPC_OUTGOING+2 {conn.notify("test",json!({"text":"x".repeat(128)}));}
        assert!(!conn.is_alive());
        assert_eq!(conn.failure_text(),"codex notification queue overflow");
    }

    #[test]
    fn a_stalled_semantic_consumer_gets_one_explicit_overflow_after_its_prefix() {
        let (tx,mut rx)=mpsc::unbounded_channel();
        let cancel=CancellationToken::new();
        let sink=Sink::new(0,tx,cancel.clone());
        for _ in 0..2200 {sink.send(AttemptMsg::Token("字".into()));}
        for _ in 0..2048 {assert!(matches!(rx.try_recv(),Ok((0,AttemptMsg::Token(_)))));}
        assert!(matches!(rx.try_recv(),Ok((0,AttemptMsg::Failed(error))) if error.contains("budget")));
        assert!(rx.try_recv().is_err());
        assert!(cancel.is_cancelled());
    }

    /// Framing: split writes, CRLF, blank lines, string ids from the server, and EOF handling.
    #[tokio::test]
    async fn jsonrpc_framing_and_dispatch() {
        let (client_end, server_end) = tokio::io::duplex(64);
        let (cr, cw) = tokio::io::split(client_end);
        let conn = RpcConn::from_io(Box::pin(cr), Box::pin(cw), pol());
        let (sr, mut sw) = tokio::io::split(server_end);
        let mut sr = BufReader::new(sr).lines();
        let mut sub = conn.subscribe("th1");
        let c2 = Arc::new(conn);
        let c3 = c2.clone();
        let req = tokio::spawn(async move { c3.request("model/list", json!({}), Duration::from_secs(2)).await });
        let line = sr.next_line().await.unwrap().unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["method"], "model/list");
        assert!(v.get("jsonrpc").is_none());
        let id = v["id"].as_i64().unwrap();
        // Notification + server request + response, written in awkward fragments.
        let blob = format!(
            "{{\"method\":\"item/agentMessage/delta\",\"params\":{{\"threadId\":\"th1\",\"turnId\":\"t\",\"itemId\":\"i\",\"delta\":\"你好\"}}}}\r\n\n{{\"id\":\"srv-7\",\"method\":\"currentTime/read\",\"params\":{{\"threadId\":\"th1\"}}}}\n{{\"id\":{id},\"result\":{{\"data\":[]}}}}\n"
        );
        for chunk in blob.as_bytes().chunks(7) {
            sw.write_all(chunk).await.unwrap();
            sw.flush().await.unwrap();
        }
        let n = sub.recv().await.unwrap();
        assert_eq!(n["params"]["delta"], "你好");
        let reply: Value = serde_json::from_str(&sr.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], "srv-7");
        assert!(reply["result"]["currentTimeAt"].is_u64());
        assert_eq!(req.await.unwrap().unwrap()["data"], json!([]));
        // Error response.
        let c4 = c2.clone();
        let req = tokio::spawn(async move { c4.request("thread/start", json!({}), Duration::from_secs(2)).await });
        let v: Value = serde_json::from_str(&sr.next_line().await.unwrap().unwrap()).unwrap();
        sw.write_all(format!("{{\"id\":{},\"error\":{{\"code\":-1,\"message\":\"nope\"}}}}\n", v["id"]).as_bytes()).await.unwrap();
        assert!(req.await.unwrap().unwrap_err().contains("nope"));
        // EOF: pending requests fail, subscriptions close, conn is dead.
        let c5 = c2.clone();
        let req = tokio::spawn(async move { c5.request("turn/start", json!({}), Duration::from_secs(5)).await });
        let _ = sr.next_line().await;
        drop(sw);
        drop(sr);
        assert!(req.await.unwrap().unwrap_err().contains("exited"));
        assert!(sub.recv().await.is_none());
        assert!(!c2.is_alive());
    }
}

#[cfg(test)]
mod persona_instruction_tests {
    use super::*;

    fn engine(grok: bool) -> CodexEngine {
        let mut cfg = CodexConfig::default();
        cfg.instructions = "old persona".into();
        cfg.grok_bot.enabled = grok;
        CodexEngine::new(cfg, &std::env::temp_dir())
    }

    #[test]
    fn default_uses_the_configured_instructions() {
        let e = engine(false);
        assert_eq!(e.developer_instructions(), e.config().effective_instructions());
    }

    #[test]
    fn override_replaces_the_base_and_keeps_the_grok_note() {
        let e = engine(false);
        e.set_instructions("new persona".into());
        assert_eq!(e.developer_instructions(), "new persona");
        let g = engine(true);
        let note = g.config().grok_bot.instructions_text();
        g.set_instructions("new persona".into());
        let got = g.developer_instructions();
        assert!(got.starts_with("new persona"), "{got}");
        if !note.is_empty() {
            assert_eq!(got, format!("new persona\n\n{note}"));
        }
    }
}
