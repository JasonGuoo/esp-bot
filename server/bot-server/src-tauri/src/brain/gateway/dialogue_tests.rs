use super::*;

#[test]
fn receipt_ignores_progress_tasks_stale_tokens_and_captions_on_audio_path() {
    use crate::brain::presentation::{PlanContext, PresentationPlanner};
    let scratch = Scratch(std::env::temp_dir().join(format!("dialogue-{}", uuid::Uuid::new_v4())));
    let brain = Brain::new(scratch.0.clone(), None, Arc::new(|_| {})).unwrap();
    let token = RuntimeToken {
        epoch: 2,
        session_id: 1,
        turn_id: 1,
        focus_generation: 0,
    };
    let scene = segments::scene_for("只有字幕。", "thinking");
    let plan = PresentationPlanner::default()
        .freeze(
            PlanContext {
                household_id: "house".into(),
                daily_conversation_id: "day".into(),
                conversation_turn_id: "source".into(),
                task_id: None,
            },
            &scene,
            None,
            false,
        )
        .unwrap();
    let segments = segments::restore(&brain, &plan).unwrap();
    let mut state = segments::Delivery::new(
        &brain,
        "device",
        "active",
        token,
        "turn".into(),
        plan,
        segments,
        vec![],
        true,
        1,
    )
    .unwrap();
    state.next(&brain).unwrap().unwrap();
    let mut session = Some(Engagement {
        dialogue: Default::default(),
        heard_summary: None,
        sleep_supported: false,
        conversation_id: "active".into(),
        token,
        last_turn: None,
        last_user: Instant::now(),
        opened: Instant::now(),
        output: None,
        input_failures: 0,
        proactive: None,
    });
    let current = crate::brain::LiveTurnContext::default();
    *current.lock().unwrap() = crate::brain::SpokenTurn {
        source: "source".into(),
        question: "下一句呢".into(),
        activation: "active".into(),
        day: "day".into(),
        ..Default::default()
    };
    let context = Some(current.clone());
    remember_segment(&mut session, &context, &state);
    state.current_spoken = Some("等一下。".into());
    state.progress_only = true;
    remember_segment(&mut session, &context, &state);
    state.progress_only = false;
    state.tasks.push_back("task".into());
    remember_segment(&mut session, &context, &state);
    state.tasks.clear();
    state.token.epoch += 1;
    remember_segment(&mut session, &context, &state);
    assert!(current.lock().unwrap().delivered.is_empty());
    state.token = token;
    for text in ["船靠岸。", "灯亮了。"] {
        state.current_spoken = Some(text.into());
        remember_segment(&mut session, &context, &state);
    }
    let rows = session
        .unwrap()
        .dialogue
        .snapshot("active", "day", 0, |_| Ok(true))
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].1.contains("船靠岸。灯亮了。"));
}

async fn silent(mode: &str) -> Rig {
    let rig = Rig::with_model_mode(mode).await;
    rig.brain
        .memory
        .update_household_settings(&json!({"history_enabled":false,"allow_cloud":false}))
        .unwrap();
    rig
}

async fn reopen(rig: &mut Rig, last: &Value) -> Value {
    rig.event("stop").await;
    let closed = send_request(
        &mut rig.socket,
        "closed",
        "session.close",
        &json!({"runtime":last}),
    )
    .await;
    assert_eq!(closed["ok"], true, "{closed}");
    let (next, _) = rig.open_chat(true).await;
    assert_ne!(last["session_id"], next["session_id"]);
    next
}

#[tokio::test]
async fn live_context_survives_followup_but_not_close() {
    timeout(Duration::from_secs(45), async {
        let mut rig = silent("http-only").await;
        let mut model = Model::start(&rig).await;
        let (mut token, _) = rig.open_chat(true).await;
        let name = format!("彩纸{}", uuid::Uuid::new_v4().simple());
        let first = format!("我们做个纸船，叫它{name}。");
        let second = "船改成潜艇，名字不变。";
        let answer = "让它去海底送信吧。";
        for (i, (q, a)) in [
            (first.as_str(), answer),
            (second, "潜艇邮差出发了。"),
            ("它叫什么？", "还用原来的名字。"),
            ("换个话题吧。", "聊聊云吧。"),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("context-{i}");
            rig.ask(&id, q, &token).await;
            let (prompt, reply) = model.pending(q).await;
            assert_eq!(prompt.matches(&name).count(), usize::from(i != 3));
            assert_eq!(prompt.contains(answer), matches!(i, 1 | 2));
            if i == 2 {
                assert!(prompt.find(&name).unwrap() < prompt.find(second).unwrap());
            }
            reply.send(a.into()).unwrap();
            let next = rig.receive_answer(&id, &token, a, true).await;
            // session.close carries the remote token, not a prepared follow-up.
            token = if i == 2 {
                reopen(&mut rig, &token).await
            } else {
                next
            };
        }
        assert_eq!(
            rig.brain.memory.household_settings().unwrap()["history_enabled"],
            false
        );
        rig.finish().await;
    })
    .await
    .expect("silent dialogue timeout");
}

#[tokio::test]
#[ignore = "local MLX and real Luna, isolated synthetic data: tools/sim-bot memory"]
async fn silent_household_recall() {
    use crate::memory::JournalInput;
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join("Xiaodai_Server");
    let mut rig = Rig::configured("codex-only", true, Some(&home)).await;
    let store = &rig.brain.memory;
    store
        .update_household_settings(&json!({
            "history_enabled":true, "allow_cloud":true, "timezone":"Australia/Perth"
        }))
        .unwrap();
    let now = crate::time::now_ms() as i64;
    let yesterday = now - 86_400_000;
    let seed = |id: &str, at, text: &str| {
        let receipt = store
            .journal_input(&JournalInput {
                turn_id: id.into(),
                activation_id: id.into(),
                utterance_id: None,
                text: text.into(),
                occurred_at_ms: at,
                input_kind: "text".into(),
                speaker_person_id: None,
                private_profile_id: None,
                allow_cloud: true,
                metadata: json!({}),
            })
            .unwrap();
        store
            .journal_finish(id, "completed", None, json!({}))
            .unwrap();
        receipt.daily_conversation_id
    };
    let old = seed(
        "seed",
        yesterday,
        "我们家的纸船游戏叫苔灯驿站，开局信物是蓝瓷纽扣。",
    );
    let worker = tokio::spawn(crate::brain::memory_worker::run(Arc::downgrade(&rig.brain)));
    let marker = "蓝瓷纽扣";
    let note = timeout(Duration::from_secs(200), async {
        loop {
            if let Some(note) = store
                .household_context_items("苔灯驿站", true)
                .unwrap()
                .into_iter()
                .find(|item| item["content"].as_str().unwrap().contains(marker))
            {
                break note;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .expect("MLX did not produce a grounded note");
    worker.abort();
    let _ = worker.await;
    assert_eq!(note["at_ms"], yesterday);
    println!("MLX {}", note["content"]);
    // Consume today's first turn so even the previous-day summary is excluded.
    let today = seed("greeting", now, "早安。");
    assert_ne!(today, old);
    assert!(!store
        .household_recent_context(&today, true)
        .unwrap()
        .to_string()
        .contains(marker));
    let (mut token, activation) = rig.open_chat(true).await;
    let q = "苔灯驿站的开局信物是什么？不记得就直接说不知道。";
    let codex = rig.brain.fast.core().codex().clone();
    for id in ["recall", "forgotten"] {
        codex.reset_thread(false).await;
        let (_, answer) = timeout(Duration::from_secs(70), async {
            rig.ask(id, q, &token).await;
            rig.complete_answer(id, &token, None, true).await
        })
        .await
        .expect("Luna response deadline");
        assert_eq!(
            rig.brain.fast.status()["last_turn"]["winner_engine"],
            "codex"
        );
        assert!(rig
            .brain
            .memory
            .household_previous_day_summary(&today, true)
            .unwrap()
            .is_none());
        println!("LUNA {id} {answer}");
        assert!(!answer.trim().is_empty());
        assert_eq!(answer.contains(marker), id == "recall", "{answer}");
        if id == "recall" {
            // The host clock does not advance while waiting for real inference.
            rig.event("tick 2200").await;
            token = reopen(&mut rig, &token).await;
            // The answer itself also contains the marker. Remove both sources.
            rig.brain.memory.forget_conversation(&activation).unwrap();
            rig.brain.memory.forget_conversation("seed").unwrap();
            assert!(!rig
                .brain
                .memory
                .household_recent_context(&today, true)
                .unwrap()
                .to_string()
                .contains(marker));
            assert!(rig
                .brain
                .memory
                .household_context_items(q, true)
                .unwrap()
                .is_empty());
        }
    }
    rig.finish().await;
}

// Real inference, no audio negotiation, ASR, TTS, pairing, or production history.
// Only the question is sent. Review tone and the model's own contribution manually, without rewarding a particular joke or sentence.
#[tokio::test]
#[ignore = "real Luna, synthetic text only: tools/sim-bot conversation"]
async fn silent_luna_conversation() {
    let mut rig = silent("codex-only").await;
    let warm = std::time::Instant::now();
    rig.brain.fast.warmup().await;
    println!("WARMUP {}ms", warm.elapsed().as_millis());
    let (mut token, _) = rig.open_chat(true).await;
    println!("PERSONA {}", rig.brain.persona.snapshot().version);
    for (i, q) in [
        "开个想象中的小店吧，叫打盹的月亮，我做面包。你给自己挑个古怪的差事。",
        "改主意了，面包不卖了，咱们只卖热汤。别的都照旧。",
        "岔开一下，为什么切洋葱会流泪？",
        "回到店里，你刚才给自己挑的差事是什么？",
        "第一位客人是一把漏雨的伞，用店名和今天卖的东西招呼它吧。",
        "我没听清，能再说一遍吗？",
        "如果它很怕把地板弄湿呢？",
        "先不演了。我今天其实有点累，不想再回答问题。",
        "我刚才给店起的什么名字？不知道就直说。",
        "换个玩法。你是一只爱收藏声音的蜗牛，最宝贝的是哪一种？",
        "它弄丢了。给这段故事一个安静的结尾。",
        "跟我排一出戏。我演灯塔，你演迷路的小船。",
        "你是谁，我是谁？",
        "现在角色互换，轮到你照亮海面了。",
        "你是谁，我是谁？",
        "别报角色了。雾散了，演出最后一句。",
    ]
    .iter()
    .enumerate()
    {
        if i == 3 {
            rig.brain.fast.core().codex().reset_thread(false).await;
        }
        let start = std::time::Instant::now();
        let id = format!("luna-{i}");
        let (next, a) = timeout(Duration::from_secs(70), async {
            rig.ask(&id, q, &token).await;
            rig.complete_answer(&id, &token, None, true).await
        })
        .await
        .expect("live text response deadline");
        let status = rig.brain.fast.status();
        println!(
            "TURN {} {}ms {} → {}",
            i + 1,
            start.elapsed().as_millis(),
            q,
            a
        );
        println!(
            "TIMING {} first_text={} first_sentence={} total={}",
            i + 1,
            status["last_turn"]["first_text_ms"],
            status["last_turn"]["first_sentence_ms"],
            status["last_turn"]["total_ms"]
        );
        assert_eq!(status["last_turn"]["winner_engine"], "codex");
        assert_eq!(status["last_turn"]["outcome"], "answered");
        assert!(!a.trim().is_empty());
        if i == 4 {
            assert!(a.contains("打盹的月亮") && a.contains("汤"), "{a}");
        }
        if i == 8 {
            assert!(
                !a.contains("打盹的月亮"),
                "new activation disclosed the old shop name"
            );
        }
        token = if i == 7 {
            let codex = rig.brain.fast.core().codex().clone();
            let old = codex.thread_id().unwrap();
            let next = reopen(&mut rig, &token).await;
            let idle = std::time::Instant::now();
            timeout(Duration::from_secs(30), async {
                while !codex.thread_id().is_some_and(|id| id != old) {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("idle primer did not prepare the next session");
            println!("IDLE_PRIMER {}ms", idle.elapsed().as_millis());
            next
        } else {
            next
        };
    }
    rig.finish().await;
}
