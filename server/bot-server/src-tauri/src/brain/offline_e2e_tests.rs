//! Offline end-to-end regressions through the real BrainHost dispatcher (the
//! same entry the console's `companion_request` uses). Every model touchpoint
//! is a fixture-driven fake from `crate::testkit`; nothing reaches a provider.
use super::*;
use crate::testkit::{codex, openai::FakeChat, opencode::FakeOpenCode, fakes_dir, Fixture, Scratch};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

struct Rig {
    host: Arc<BrainHost>,
    chat: Vec<FakeChat>,
    oc: FakeOpenCode,
    events: Arc<StdMutex<Vec<Value>>>,
    codex: Option<(fast_responder::codex::Connector, Arc<codex::CodexLog>)>,
    race_at_start: bool,
    scratch: Scratch,
}

struct Options { mode: &'static str, routes: Vec<(&'static str, &'static str)>, race_at_start: bool }
impl Default for Options {
    fn default() -> Self { Self { mode: "http-only", routes: vec![("chat_companion", "primary")], race_at_start: true } }
}

impl Rig {
    async fn new() -> Self { Self::with(Options::default()).await }
    async fn with(options: Options) -> Self {
        let scratch = Scratch::new("e2e");
        let oc = FakeOpenCode::start(Fixture::load("opencode_tools")).await;
        let mut chat = Vec::new();
        for (fixture, route) in &options.routes { chat.push(FakeChat::start(Fixture::load(fixture), route).await); }
        let mut cfg = settings::BrainConfig::default();
        cfg.brain_core.mode = options.mode.into();
        cfg.auto_start = false;
        cfg.gateway.enabled = false;
        oc.configure(&mut cfg.harness);
        let worker = fakes_dir().join("local-models/worker.py");
        cfg.models.script = Some(worker.clone());
        cfg.models.model_dir = Some(scratch.0.join("fake-models"));
        cfg.models.python = "python3".into();
        std::fs::create_dir_all(scratch.0.join("fake-models")).unwrap();
        settings::save(&scratch.0, &cfg).unwrap();
        let events: Arc<StdMutex<Vec<Value>>> = Arc::default();
        let sink_events = events.clone();
        let host = BrainHost::new(scratch.0.clone(), Some(worker), Arc::new(move |e| sink_events.lock().unwrap().push(e)), None, None);
        let codex = (options.mode != "http-only").then(|| codex::connector(Fixture::load("codex_luna")));
        let rig = Self { host, chat, oc, events, codex, race_at_start: options.race_at_start, scratch };
        rig.point_at_fakes();
        rig
    }
    fn brain(&self) -> Arc<Brain> { self.host.get().unwrap() }
    /// The brain is rebuilt by service.reload; every build is re-pointed at the fakes.
    fn point_at_fakes(&self) {
        let brain = self.brain();
        let routes: Vec<(&str, u16)> = self.chat.iter().map(|c| (c.route.as_str(), c.port)).collect();
        brain.fast.use_loopback_routes(&routes, self.race_at_start, 400);
        if let Some((connector, _)) = &self.codex { brain.fast.use_codex_connector(connector.clone()); }
    }
    async fn start(&self) {
        let started = self.host.dispatch("service.start", json!({})).await.unwrap();
        assert_eq!(started["harness"]["running"], true, "{started}");
    }
    async fn say(&self, turn: &str, text: &str) -> Result<Value, String> {
        self.host.dispatch("assistant.turn", json!({"turn_id":turn,"conversation_id":"e2e-chat","text":text,"speak":false})).await
    }
    /// Spoken text with the sentence joiner's spaces removed (the splitter joins sentences with a space).
    fn speech(reply: &Value) -> String { reply["scene"]["speech"].as_str().unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect() }
    fn event_kinds(&self) -> Vec<String> { self.events.lock().unwrap().iter().filter_map(|e| e["kind"].as_str().map(str::to_owned)).collect() }
    async fn stop(self) { let _ = self.host.dispatch("service.stop", json!({})).await; }
}

#[tokio::test]
async fn chat_turn_streams_the_fixture_reply_through_the_brain_host() {
    let rig = Rig::new().await;
    rig.start().await;
    let reply = rig.say("e2e-hello", "你好").await.unwrap();
    assert_eq!(Rig::speech(&reply), "你好呀，我是小呆。今天想聊点什么？");
    assert_eq!(rig.chat[0].answered_by(), ["greeting"]);
    assert!(rig.oc.prompts().is_empty(), "plain chat must not reach OpenCode");
    let body = &rig.chat[0].bodies()[0];
    assert_eq!(body["stream"], true);
    assert!(body["messages"][0]["content"].as_str().unwrap().contains("小呆"), "persona system prompt missing");
    rig.stop().await;
}

#[tokio::test]
async fn previous_turns_reach_the_next_prompt() {
    let rig = Rig::new().await;
    rig.start().await;
    rig.host.dispatch("household.settings.set", json!({"history_enabled":true,"allow_cloud":true,"retention_days":7})).await.unwrap();
    rig.say("e2e-name", "我叫小明").await.unwrap();
    let reply = rig.say("e2e-recall", "我刚才说了什么").await.unwrap();
    assert_eq!(Rig::speech(&reply), "你刚才说了你的名字。");
    assert!(rig.chat[0].last_prompt().contains("我叫小明"), "recent dialogue was not sent to the model");
    rig.stop().await;
}

#[tokio::test]
async fn tool_words_pre_route_the_turn_to_the_opencode_harness() {
    let rig = Rig::new().await;
    rig.start().await;
    let reply = rig.say("e2e-sheet", "帮我做一份练习题").await.unwrap();
    assert_eq!(Rig::speech(&reply), "练习题准备好了。");
    assert_eq!(rig.chat[0].requests(), 0, "the fast core must not see a tool request");
    let prompts = rig.oc.prompts();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["text"], "帮我做一份练习题");
    assert_eq!(prompts[0]["metadata"]["xiaodai_turn_id"], "e2e-sheet");
    rig.stop().await;
}

#[tokio::test]
async fn the_cores_handoff_mark_escalates_to_opencode() {
    let rig = Rig::new().await;
    rig.start().await;
    let reply = rig.say("e2e-handoff", "这个交给后台吧").await.unwrap();
    assert_eq!(Rig::speech(&reply), "后台助手处理好了。");
    assert_eq!(rig.chat[0].answered_by(), ["explicit-handoff"]);
    assert_eq!(rig.oc.prompts().len(), 1);
    assert!(!Rig::speech(&reply).contains(fast_core::ESCALATE_MARK), "the mark must never be spoken");
    rig.stop().await;
}

#[tokio::test]
async fn opencode_quota_failure_falls_back_to_the_next_route_on_a_fork() {
    let rig = Rig::new().await;
    rig.start().await;
    let reply = rig.say("e2e-quota", "帮我查一下额度用完没有").await.unwrap();
    assert_eq!(Rig::speech(&reply), "我查到了：今天是晴天。");
    assert_eq!(rig.oc.answered_by(), ["quota", "search"]);
    assert!(rig.oc.calls().iter().any(|c| c.starts_with("POST fork")), "fallback must fork before the failed input");
    let kinds = rig.event_kinds();
    assert!(kinds.iter().any(|k| k == "harness_route_failed"), "{kinds:?}");
    rig.stop().await;
}

#[tokio::test]
async fn first_token_wins_the_route_race_and_the_loser_is_cancelled() {
    let rig = Rig::with(Options { routes: vec![("route_race", "slow"), ("route_race", "fast")], ..Default::default() }).await;
    rig.start().await;
    let started = Instant::now();
    let reply = rig.say("e2e-race", "随便聊聊").await.unwrap();
    assert_eq!(Rig::speech(&reply), "快路线先到。第二句也来了。");
    assert!(started.elapsed() < Duration::from_millis(2500), "waited for the slow route: {:?}", started.elapsed());
    rig.chat[0].wait_cancelled(1).await;
    assert_eq!(rig.chat[0].counters().completed.load(std::sync::atomic::Ordering::SeqCst), 0, "the loser streamed to completion");
    rig.stop().await;
}

#[tokio::test]
async fn failed_and_hung_routes_fail_over_to_a_healthy_one() {
    let rig = Rig::with(Options { routes: vec![("route_race", "broken"), ("route_race", "provider-error"), ("route_race", "hung"), ("route_race", "fast")], ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-failover", "随便聊聊").await.unwrap();
    assert_eq!(Rig::speech(&reply), "快路线先到。第二句也来了。");
    rig.chat[2].wait_cancelled(1).await;
    rig.stop().await;
}

#[tokio::test]
async fn a_stream_cut_after_the_first_token_escalates_instead_of_speaking_half_an_answer() {
    let rig = Rig::with(Options { routes: vec![("route_race", "truncated")], ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-truncated", "随便聊聊").await.unwrap();
    assert_eq!(Rig::speech(&reply), "后台助手处理好了。");
    assert!(rig.event_kinds().iter().any(|k| k == "brain.escalated"));
    rig.stop().await;
}

#[tokio::test]
async fn staggered_routes_start_the_backup_only_after_the_first_token_timeout() {
    let rig = Rig::with(Options { routes: vec![("route_race", "hung"), ("route_race", "fast")], race_at_start: false, ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-stagger", "随便聊聊").await.unwrap();
    assert_eq!(Rig::speech(&reply), "快路线先到。第二句也来了。");
    assert_eq!(rig.chat[0].requests(), 1);
    assert_eq!(rig.chat[1].requests(), 1, "backup route must start after the first-token timeout");
    rig.stop().await;
}

#[tokio::test]
async fn every_fast_route_failing_hands_the_turn_to_opencode() {
    let rig = Rig::with(Options { routes: vec![("route_race", "broken"), ("route_race", "provider-error")], ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-allfail", "随便聊聊").await;
    let kinds = rig.event_kinds();
    match reply {
        Ok(reply) => {
            assert_eq!(Rig::speech(&reply), "后台助手处理好了。", "unexpected fallback answer");
            assert_eq!(rig.oc.prompts().len(), 1);
        }
        Err(error) => panic!("all-route failure surfaced instead of falling back: {error}; {kinds:?}"),
    }
    rig.stop().await;
}

#[tokio::test]
async fn cancelling_an_in_flight_turn_drops_the_provider_stream() {
    let rig = Rig::new().await;
    rig.start().await;
    let host = rig.host.clone();
    let turn = tokio::spawn(async move {
        host.dispatch("assistant.turn", json!({"turn_id":"e2e-wait","conversation_id":"e2e-chat","text":"你就一直等着","speak":false})).await
    });
    rig.chat[0].wait_requests(1).await;
    rig.host.dispatch("assistant.cancel", json!({"turn_id":"e2e-wait"})).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(10), turn).await.expect("cancel did not end the turn").unwrap();
    assert!(result.is_err(), "a cancelled turn produced an answer: {result:?}");
    rig.chat[0].wait_cancelled(1).await;
    // The brain stays usable after the cancellation.
    assert_eq!(Rig::speech(&rig.say("e2e-after-cancel", "你好").await.unwrap()), "你好呀，我是小呆。今天想聊点什么？");
    rig.stop().await;
}

#[tokio::test]
async fn persona_reload_mid_turn_keeps_the_snapshot_and_the_next_turn_uses_the_new_persona() {
    let rig = Rig::new().await;
    rig.start().await;
    let copied = rig.host.dispatch("persona.copy_bundled", json!({})).await.unwrap();
    let dir = std::path::PathBuf::from(copied["dir"].as_str().unwrap());
    let before = rig.host.dispatch("persona.get", json!({})).await.unwrap();
    let file = before["blocks"][0]["file"].as_str().unwrap().to_owned();
    let host = rig.host.clone();
    let slow = tokio::spawn(async move {
        host.dispatch("assistant.turn", json!({"turn_id":"e2e-slow","conversation_id":"e2e-chat","text":"你慢一点回答","speak":false})).await
    });
    rig.chat[0].wait_requests(1).await;
    let original = std::fs::read_to_string(dir.join(&file)).unwrap();
    std::fs::write(dir.join(&file), format!("{original}\n离线回归人设标记。\n")).unwrap();
    let reloaded = rig.host.dispatch("persona.reload", json!({})).await.unwrap();
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(reloaded["changed"], true);
    let slow = slow.await.unwrap().unwrap();
    assert_eq!(Rig::speech(&slow), "我慢慢想好了，答案在这里。");
    let first_prompt = rig.chat[0].bodies()[0]["messages"][0]["content"].as_str().unwrap().to_owned();
    assert!(!first_prompt.contains("离线回归人设标记"), "the in-flight turn saw the new persona");
    rig.say("e2e-after-reload", "你好").await.unwrap();
    assert!(rig.chat[0].last_prompt().contains("离线回归人设标记"), "the next turn kept the old persona");
    rig.stop().await;
}

#[tokio::test]
async fn invalid_persona_edit_is_rejected_and_turns_keep_the_current_persona() {
    let rig = Rig::new().await;
    rig.start().await;
    let copied = rig.host.dispatch("persona.copy_bundled", json!({})).await.unwrap();
    let dir = std::path::PathBuf::from(copied["dir"].as_str().unwrap());
    let before = rig.host.dispatch("persona.get", json!({})).await.unwrap();
    let file = before["blocks"][0]["file"].as_str().unwrap().to_owned();
    std::fs::write(dir.join(&file), "").unwrap();
    let failed = rig.host.dispatch("persona.reload", json!({})).await.unwrap();
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["kept"]["hash"], before["hash"]);
    assert_eq!(Rig::speech(&rig.say("e2e-kept", "你好").await.unwrap()), "你好呀，我是小呆。今天想聊点什么？");
    rig.stop().await;
}

#[tokio::test]
async fn a_settings_swap_never_overlaps_a_running_turn() {
    let rig = Rig::new().await;
    rig.start().await;
    let host = rig.host.clone();
    let slow = tokio::spawn(async move {
        host.dispatch("assistant.turn", json!({"turn_id":"e2e-swap","conversation_id":"e2e-chat","text":"你就一直等着","speak":false})).await
    });
    rig.chat[0].wait_requests(1).await;
    let mut config: settings::BrainConfig = serde_json::from_value(rig.host.dispatch("config.read", json!({})).await.unwrap()).unwrap();
    config.brain_core.memory_context_chars = 4321;
    rig.host.dispatch("config.save", serde_json::to_value(&config).unwrap()).await.unwrap();
    let old = rig.brain();
    let reloaded = tokio::time::timeout(Duration::from_secs(15), rig.host.dispatch("service.reload", json!({}))).await
        .expect("service.reload deadlocked behind the running turn").unwrap();
    assert_eq!(reloaded["ready"], true);
    // The old turn was cancelled before the swap; it can never answer afterwards.
    let result = tokio::time::timeout(Duration::from_secs(5), slow).await.unwrap().unwrap();
    assert!(result.is_err(), "turn survived the swap: {result:?}");
    let new = rig.brain();
    assert!(!Arc::ptr_eq(&old, &new));
    assert_eq!(new.config.brain_core.memory_context_chars, 4321);
    rig.point_at_fakes();
    rig.start().await;
    assert_eq!(Rig::speech(&rig.say("e2e-after-swap", "你好").await.unwrap()), "你好呀，我是小呆。今天想聊点什么？");
    rig.stop().await;
}

#[tokio::test]
async fn household_settings_mutation_waits_for_the_turn_gate() {
    let rig = Rig::new().await;
    rig.start().await;
    let host = rig.host.clone();
    let slow = tokio::spawn(async move {
        host.dispatch("assistant.turn", json!({"turn_id":"e2e-gate","conversation_id":"e2e-chat","text":"你就一直等着","speak":false})).await
    });
    rig.chat[0].wait_requests(1).await;
    let set = tokio::time::timeout(Duration::from_secs(15),
        rig.host.dispatch("household.settings.set", json!({"history_enabled":true,"allow_cloud":true,"retention_days":7}))).await
        .expect("household mutation deadlocked").unwrap();
    assert_eq!(set["history_enabled"], true, "{set}");
    let result = tokio::time::timeout(Duration::from_secs(5), slow).await.unwrap().unwrap();
    assert!(result.is_err(), "memory-changing mutation must cancel the running turn first: {result:?}");
    rig.stop().await;
}

#[tokio::test]
async fn spoken_audio_goes_through_fake_asr_and_tts_workers() {
    use base64::Engine;
    let rig = Rig::new().await;
    rig.start().await;
    let wav = base64::engine::general_purpose::STANDARD.encode(b"RIFF....WAVEtag:greeting");
    let reply = rig.host.dispatch("assistant.turn", json!({"turn_id":"e2e-voice","conversation_id":"e2e-chat","wav_base64":wav,"speak":true})).await.unwrap();
    assert_eq!(reply["transcript"], "小呆你好");
    assert_eq!(Rig::speech(&reply), "你好呀，我是小呆。今天想聊点什么？");
    let silent = base64::engine::general_purpose::STANDARD.encode(b"RIFF....WAVEtag:silence");
    let err = rig.host.dispatch("assistant.turn", json!({"turn_id":"e2e-silent","conversation_id":"e2e-chat","wav_base64":silent,"speak":false})).await.unwrap_err();
    assert!(err.contains("no_speech"), "{err}");
    assert_eq!(rig.chat[0].requests(), 1, "failed ASR must not reach the model");
    rig.stop().await;
}

#[tokio::test]
async fn background_memory_extraction_uses_the_fake_extractor() {
    let rig = Rig::new().await;
    let model = rig.scratch.0.join("models/memory-qwen3-4b");
    std::fs::create_dir_all(&model).unwrap();
    for name in ["config.json", "model.safetensors", "chat_template.jinja"] { std::fs::write(model.join(name), "{}").unwrap(); }
    rig.start().await;
    rig.host.dispatch("household.settings.set", json!({"history_enabled":true,"allow_cloud":true,"retention_days":7})).await.unwrap();
    rig.say("e2e-memory", "我周末想去看恐龙").await.unwrap();
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        let memories = rig.host.dispatch("household.memories", json!({})).await.unwrap();
        if memories.to_string().contains("孩子说想去看恐龙展") { break; }
        assert!(Instant::now() < deadline, "extraction never landed: {memories} jobs={}", rig.host.dispatch("household.jobs", json!({})).await.unwrap());
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    rig.stop().await;
}

#[tokio::test]
async fn luna_turn_streams_and_calls_the_host_tool_through_the_fake_app_server() {
    let rig = Rig::with(Options { mode: "codex-only", routes: vec![], ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-luna", "我们聊聊天").await.unwrap();
    assert_eq!(Rig::speech(&reply), "我是露娜驱动的小呆，很高兴和你聊天。");
    let reply = rig.say("e2e-luna-sleep", "你去睡觉吧").await.unwrap();
    let (_, log) = rig.codex.as_ref().unwrap();
    let receipts = log.tool_replies.lock().unwrap().clone();
    assert_eq!(receipts.len(), 1, "host tool was not invoked");
    // A console turn has no device target: the host must refuse, never fake success.
    assert!(!receipts[0].to_string().contains("\"applied\""), "{receipts:?}");
    assert!(Rig::speech(&reply).contains("睡觉"), "{reply}");
    rig.stop().await;
}

#[tokio::test]
async fn luna_failure_hands_the_turn_to_opencode() {
    let rig = Rig::with(Options { mode: "codex-only", routes: vec![], ..Default::default() }).await;
    rig.start().await;
    let reply = rig.say("e2e-luna-fail", "这里会出错").await.unwrap();
    assert_eq!(Rig::speech(&reply), "后台助手处理好了。");
    assert_eq!(rig.oc.prompts().len(), 1);
    rig.stop().await;
}
