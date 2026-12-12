// Real TLS peer and real durable inbox. No service credentials or real models.
type TestSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn submit_text(socket: &mut TestSocket, id: &str, text: &str, token: &Value) {
    socket
        .send(Message::Text(
            json!({"v":3,"type":"request","id":id,"method":"assistant.text",
        "payload":{"text":text,"runtime":token}})
            .to_string(),
        ))
        .await
        .unwrap();
}

// The poller runs once a second. Wait for actual readiness instead of
// assuming a fixed sleep covers polling and a cold Python worker startup.
async fn prepared_result(brain: &Brain, conversation: &str, text: &str) -> String {
    let mut progress = brain.progress();
    let task = activation_task(
        brain,
        conversation,
        text,
        crate::brain::tasks::TaskState::Succeeded,
    );
    timeout(Duration::from_secs(10), async {
        loop {
            let event = progress.recv().await.unwrap();
            if event["kind"] == "test.lead_prepared" && event["task_id"] == task {
                break;
            }
        }
    })
    .await
    .expect("gateway did not prepare the task result");
    task
}

async fn hear_summary(
    brain: &Brain,
    socket: &mut TestSocket,
    conversation: &str,
    token: &mut Value,
) -> String {
    let task = prepared_result(brain, conversation, &"资".repeat(120)).await;
    token["epoch"] = json!(8);
    token["turn_id"] = json!(2);
    submit_text(socket, "summary", "", token).await;
    let messages = read_until(socket, Duration::from_secs(5), |e| {
        e["event"] == "presentation.segment"
    })
    .await;
    let mut report = messages
        .iter()
        .find(|e| e["event"] == "presentation.segment")
        .expect("summary")["payload"]
        .clone();
    report["runtime"] = token.clone();
    report["status"] = json!("completed");
    assert_eq!(
        send_request(socket, "heard", "presentation.segment.report", &report).await["ok"],
        true
    );
    assert_eq!(
        brain.tasks.inbox_state(&task).unwrap().as_deref(),
        Some("partial")
    );
    token["epoch"] = json!(9);
    token["turn_id"] = json!(3);
    task
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn responsive_stop_during_locked_delivery() {
    let (brain, mut socket, conversation, mut token) = presented_session(true, false).await;
    activation_task(
        &brain,
        &conversation,
        "恐龙资料",
        crate::brain::tasks::TaskState::Succeeded,
    );
    let db = rusqlite::Connection::open(brain.tasks.root.join("tasks.sqlite3")).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    token["epoch"] = json!(8);
    token["turn_id"] = json!(2);
    let started = Instant::now();
    submit_text(&mut socket, "ask", "星星为什么会发光", &token).await;
    let stop = timeout(
        Duration::from_millis(400),
        send_request(
            &mut socket,
            "stop",
            "assistant.cancel",
            &json!({"runtime":token}),
        ),
    )
    .await;
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(stop.expect("Stop queued behind SQLite")["ok"], true);
    println!("locked delivery stop {:?}", started.elapsed());
    brain.stop().await.unwrap();
}

#[tokio::test]
async fn responsive_decline_only_settles_the_heard_summary() {
    let (brain, mut socket, conversation, mut token) = presented_session(true, false).await;
    let a = hear_summary(&brain, &mut socket, &conversation, &mut token).await;
    let b = activation_task(
        &brain,
        "other-activation",
        &"家".repeat(120),
        crate::brain::tasks::TaskState::Succeeded,
    );
    let row = brain.tasks.inbox_row(&b).unwrap().unwrap();
    let v = brain
        .tasks
        .claim_delivery(&row.delivery_id, row.revision, "other-lease", "other-play")
        .unwrap();
    brain
        .tasks
        .apply_playback(
            &row.delivery_id,
            v,
            "other-lease",
            true,
            &row.summary,
            false,
        )
        .unwrap();
    submit_text(&mut socket, "no", "不用了", &token).await;
    timeout(Duration::from_secs(4), async {
        while brain.tasks.inbox_state(&a).unwrap().as_deref() != Some("delivered") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        brain.tasks.inbox_state(&b).unwrap().as_deref(),
        Some("partial")
    );
    brain.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn responsive_stop_during_expansion() {
    let dir = std::env::temp_dir().join(format!("expand-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let script = dir.join("worker.py");
    std::fs::write(
        &script,
        r#"import json,sys,pathlib,time
for line in sys.stdin:
    msg=json.loads(line)
    if "资"*80 in msg["payload"].get("text",""):
        pathlib.Path(__file__).with_suffix(".busy").touch()
        time.sleep(8)
    print(json.dumps({"id":msg["id"],"ok":False,"error":"no_audio"}),flush=True)
"#,
    )
    .unwrap();
    let (brain, mut socket, conversation, mut token) =
        presented_session_asr(false, &script, &dir).await;
    let task = hear_summary(&brain, &mut socket, &conversation, &mut token).await;
    submit_text(&mut socket, "expand", "好", &token).await;
    timeout(Duration::from_secs(4), async {
        while !script.with_extension("busy").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("expanded text sent to worker");
    let started = Instant::now();
    let stop = timeout(
        Duration::from_millis(400),
        send_request(
            &mut socket,
            "stop",
            "assistant.cancel",
            &json!({"runtime":token}),
        ),
    )
    .await;
    assert_eq!(stop.expect("Stop queued behind synthesis")["ok"], true);
    println!("expansion stop {:?}", started.elapsed());
    token["epoch"] = json!(10);
    token["turn_id"] = json!(4);
    let begun=send_request(&mut socket,"fresh","audio.begin",&json!({"stream_id":333,"format":"pcm_s16le","sample_rate":16000,"channels":1,"runtime":token})).await;
    assert_eq!(begun["ok"], true, "{begun}");
    assert_eq!(
        brain.tasks.inbox_state(&task).unwrap().as_deref(),
        Some("partial")
    );
    brain.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn responsive_stop_during_segment_commit() {
    let (brain, mut socket, conversation, mut token) = presented_session(true, false).await;
    let task = prepared_result(&brain, &conversation, "资料好了").await;
    token["epoch"] = json!(8);
    token["turn_id"] = json!(2);
    submit_text(&mut socket, "read", "", &token).await;
    let messages = read_until(&mut socket, Duration::from_secs(5), |e| {
        e["event"] == "presentation.segment"
    })
    .await;
    let mut report = messages
        .iter()
        .find(|e| e["event"] == "presentation.segment")
        .expect("result")["payload"]
        .clone();
    report["runtime"] = token.clone();
    report["status"] = json!("completed");
    let db = rusqlite::Connection::open(brain.tasks.root.join("tasks.sqlite3")).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    socket
        .send(Message::Text(
            json!({"v":3,"type":"request","id":"blocked-report",
        "method":"presentation.segment.report","payload":report})
            .to_string(),
        ))
        .await
        .unwrap();
    let duplicate = send_request(
        &mut socket,
        "duplicate",
        "presentation.segment.report",
        &report,
    )
    .await;
    assert_eq!(duplicate["error"]["code"], "presentation_receipt_stale");
    token["epoch"] = json!(9);
    token["turn_id"] = json!(3);
    let begin=timeout(Duration::from_millis(400),send_request(&mut socket,"follow","audio.begin",
        &json!({"stream_id":444,"format":"pcm_s16le","sample_rate":16000,"channels":1,"runtime":token}))).await;
    assert_eq!(begin.expect("capture waited for disk")["ok"], true);
    let started = Instant::now();
    let stop = timeout(
        Duration::from_millis(400),
        send_request(
            &mut socket,
            "stop",
            "assistant.cancel",
            &json!({"runtime":token}),
        ),
    )
    .await;
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(stop.expect("Stop waited for durable receipt")["ok"], true);
    println!("receipt stop {:?}", started.elapsed());
    let events = read_until(&mut socket, Duration::from_secs(3), |e| {
        e["id"] == "blocked-report"
    })
    .await;
    assert!(
        events
            .iter()
            .any(|e| e["id"] == "blocked-report" && e["ok"] == false),
        "{events:?}"
    );
    assert!(events.iter().all(|e| e["event"] != "presentation.segment"));
    assert_ne!(
        brain.tasks.inbox_state(&task).unwrap().as_deref(),
        Some("delivered")
    );
    brain.stop().await.unwrap();
}
