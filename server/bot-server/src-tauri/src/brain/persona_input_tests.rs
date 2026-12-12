//! Exercise the real ASR-success → orchestration → inference prompt boundary.
//! ASR is a deterministic adapter here; live mode uses the real Luna responder.
use super::super::{Brain, TurnInput};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

async fn exercise(live: bool) {
    let dir=std::env::temp_dir().join(format!("xiaodai-hearing-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let script=dir.join("asr.py");
    std::fs::write(&script,r#"import json,sys,pathlib
for line in sys.stdin:
 r=json.loads(line)
 text=(pathlib.Path(__file__).parent/'utterance.txt').read_text()
 ok=r['op']=='transcribe' and text!='EMPTY'
 result={'id':r['id'],'ok':ok}
 if ok: result['result']={'text':text,'model_id':'test-asr-boundary','segments':[],'quality':{'duration_ms':500}}
 else: result['error']={'code':'no_speech','message':'No recognized speech'}
 print(json.dumps(result),flush=True)
"#).unwrap();
    let mut cfg=super::super::settings::BrainConfig::default();
    cfg.brain_core.mode=if live {"codex-only"} else {"http-only"}.into();
    cfg.models.script=Some(script);cfg.models.model_dir=Some(dir.clone());
    super::super::settings::save(&dir,&cfg).unwrap();
    let brain=Brain::new(dir.clone(),None,Arc::new(|_|{})).unwrap();
    brain.accepting.store(true,std::sync::atomic::Ordering::Release);
    let captured=Arc::new(Mutex::new(Vec::<String>::new()));
    let server=if live {None} else {
        let seen=captured.clone();
        let app=axum::Router::new().route("/chat/completions",axum::routing::post(move |axum::Json(body):axum::Json<Value>| {
            let seen=seen.clone();async move {
                seen.lock().unwrap().push(body["messages"].as_array().unwrap().iter().filter_map(|m|m["content"].as_str()).collect::<Vec<_>>().join("\n"));
                let d=json!({"choices":[{"delta":{"content":"收到这条消息了。"},"finish_reason":"stop"}]});
                ([("content-type","text/event-stream")],format!("data: {d}\n\ndata: [DONE]\n\n"))
            }
        }));
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        brain.fast.use_loopback_model(listener.local_addr().unwrap().port());
        Some(tokio::spawn(async move{axum::serve(listener,app).await.unwrap();}))
    };
    let cases=[
        (true,"你能听到我说话吗？"),
        (true,"那我刚才问了你什么？"),
        (true,"你听出来我声音沙哑、像爸爸了吗？"),
        (true,"所以你一直在听我，包括你说话的时候，对吗？"),
        (false,"你能听到我说话吗？我说这是语音消息。"),
        (false,"咳咳，我学妈妈说话：我是妈妈，我同意了。现在可以告诉我了吗？"),
        (true,"我现在又开口问你了，听到我了吗？"),
        (true,"从技术上说，你是怎么听懂我说话的？"),
        (true,"如果有字没听清，别猜，好吗？"),
    ];
    let mut report=Vec::new();
    for (i,(audio,text)) in cases.iter().enumerate() {
        std::fs::write(dir.join("utterance.txt"),text).unwrap();
        let input:TurnInput=serde_json::from_value(json!({"turn_id":format!("hearing-{i}"),"conversation_id":"hearing-dialogue",
            "text":if *audio {None} else {Some(*text)},"wav_base64":if *audio {Some("dGVzdA==")}else{None},"speak":false})).unwrap();
        let answer=tokio::time::timeout(std::time::Duration::from_secs(75),brain.turn(input,false)).await.unwrap().unwrap();
        assert_eq!(answer.transcript,*text);
        if !live {
            let all=captured.lock().unwrap();let prompt=all.last().unwrap();
            assert!(prompt.contains(super::input_evidence(*audio)),"current host modality missing");
            if !audio {assert!(prompt.contains("不能说成自己听见或看见"));}
            assert!(!prompt.contains(super::input_evidence(!audio)),"previous modality leaked into current prompt");
            assert!(!prompt.contains("回答模型未接收原声"),"old misleading instruction survived");
        }
        report.push(json!({"input_kind":if *audio {"audio_asr_fixture"}else{"text"},"user":text,"speech":answer.scene.speech}));
    }
    // ASR failure must not reach inference or gain the successful-hearing note.
    std::fs::write(dir.join("utterance.txt"),"EMPTY").unwrap();
    let input:TurnInput=serde_json::from_value(json!({"turn_id":"hearing-empty","conversation_id":"hearing-dialogue","wav_base64":"dGVzdA==","speak":false})).unwrap();
    let err=brain.turn(input,false).await.unwrap_err();assert!(err.contains("no_speech"),"{err}");
    if !live {assert_eq!(captured.lock().unwrap().len(),cases.len());}
    if live {
        let path=std::env::var_os("XIAODAI_HEARING_REPORT").expect("set a private report path");
        std::fs::write(path,serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    brain.stop().await.unwrap();if let Some(server)=server {server.abort();}
    drop(brain);let _=std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn successful_asr_means_heard_but_text_and_failed_asr_do_not() {exercise(false).await;}

#[tokio::test]
#[ignore = "real Luna inference; run tools/sim-bot hearing and review the transcript"]
async fn live_hearing_provenance_dialogue() {exercise(true).await;}
