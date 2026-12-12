use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

// Real TLS gateway + authenticated PCM socket. Only ASR is replaced: an
// intentional model error produces a cached clip without invoking any model.
#[tokio::test]
async fn pcm_closed_after_written_end_waits_for_hardware_receipt() {
    closed_pcm_scenario("sent").await;
}

#[tokio::test]
async fn closed_pcm_before_ready_or_during_send_is_fenced_and_next_turn_recovers() {
    for stage in ["before_ready","sending"] {closed_pcm_scenario(stage).await;}
}

#[tokio::test]
async fn normal_pcm_completion_keeps_receipt_order_and_allows_next_turn() {
    closed_pcm_scenario("finished").await;
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn confirmed_speech_over_wss_does_not_cancel_or_consume_playback() {
    closed_pcm_scenario("probe").await;
}

async fn closed_pcm_scenario(stage: &str) {
    let root=std::env::temp_dir().join(format!("xiaodai-pcm-close-{}",uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let script=root.join("worker.py");
    std::fs::write(&script,r#"import json,sys
for line in sys.stdin:
    msg=json.loads(line)
    if msg['op']=='transcribe' and len(msg['payload']['wav_base64'])>20000:
        print(json.dumps({'id':msg['id'],'ok':True,'result':{'text':'等一下。'}}),flush=True)
        continue
    print(json.dumps({'id':msg['id'],'ok':False,'error':{'code':'model_error','message':'injected ASR failure'}}),flush=True)
"#).unwrap();
    for quick in [false,true] { for live in [false,true] {
        let (brain,mut socket,conversation,token)=presented_session_with(quick,live,false,Some((script.clone(),root.clone()))).await;
        brain.accepting.store(true,std::sync::atomic::Ordering::Release);
        let turn_id=format!("{conversation}-1");
        let line=crate::brain::voice_lines::failure_line("model_error",&turn_id).unwrap().0;
        brain.failure_audio.lock().await.insert(line.into(),json!({"wav_base64":STANDARD.encode(media::pcm_wav(&vec![0;if stage=="sending" {32000} else {3200}])),"duration_ms":100}));
        let begun=send_request(&mut socket,"begin","audio.begin",&json!({"runtime":token,"stream_id":170,
            "format":"pcm_s16le","sample_rate":16000,"channels":1,"transport":"plain_tcp_v1"})).await;
        assert_eq!(begun["ok"],true,"{begun}");
        let config=&begun["payload"]["plain_audio"];
        let hex=config["key"].as_str().unwrap();
        let secret=(0..32).map(|i|u8::from_str_radix(&hex[i*2..i*2+2],16).unwrap()).collect::<Vec<_>>();
        let key=ring::hmac::Key::new(ring::hmac::HMAC_SHA256,&secret);
        let mut pcm=TcpStream::connect((config["host"].as_str().unwrap(),config["port"].as_u64().unwrap() as u16)).await.unwrap();
        for seq in 0..3 {
            let mut body=vec![b'I'];body.extend(media::output_frame(170,seq,&[0;640]));
            let tag=ring::hmac::sign(&key,&body);body.extend_from_slice(tag.as_ref());
            pcm.write_all(&(body.len() as u32).to_be_bytes()).await.unwrap();pcm.write_all(&body).await.unwrap();
        }
        socket.send(Message::Text(json!({"v":3,"type":"request","id":"commit","method":"audio.commit",
            "payload":{"runtime":token,"stream_id":170,"frames":3}}).to_string())).await.unwrap();
        let messages=read_until(&mut socket,Duration::from_secs(5),|m|m["event"]=="presentation.segment").await;
        let segment=messages.iter().find(|m|m["event"]=="presentation.segment").unwrap_or_else(||panic!("{messages:?}"));
        let stream=segment["payload"]["audio"]["stream_id"].clone();
        assert!(stream.is_number(),"{segment}");
        if stage!="before_ready" {
            assert_eq!(send_request(&mut socket,"ready","audio.playback.ready",&json!({"runtime":token,"stream_id":stream})).await["ok"],true);
            if matches!(stage,"sent"|"finished"|"probe") {
                let sent=read_until(&mut socket,Duration::from_secs(2),|m|m["event"]=="audio.complete").await;
                assert!(sent.iter().any(|m|m["event"]=="audio.complete"),"{sent:?}");
            } else {
                let mut header=[0;4];
                timeout(Duration::from_secs(2),pcm.read_exact(&mut header)).await.unwrap().unwrap();
                let mut body=vec![0;u32::from_be_bytes(header) as usize];
                pcm.read_exact(&mut body).await.unwrap();
                assert_eq!(body[0],b'O',"the first frame actually reached the peer");
            }
        }
        if matches!(stage,"sent"|"finished"|"probe") {
            if stage=="sent" {
                // Drain through E, then close before sending any hardware
                // receipt: this ordering is legal for compatibility firmware.
                loop {
                    let mut len=[0;4];pcm.read_exact(&mut len).await.unwrap();
                    let mut body=vec![0;u32::from_be_bytes(len) as usize];pcm.read_exact(&mut body).await.unwrap();
                    if body[0]==b'E' {break;}
                }
                pcm.shutdown().await.unwrap();
                let pending=read_until(&mut socket,Duration::from_millis(100),|_|false).await;
                assert!(!pending.iter().any(|m|m["event"]=="audio.cancelled"),"E is written; wait for hardware: {pending:?}");
            }
            let started=send_request(&mut socket,"started","audio.playback.report",&json!({"runtime":token,"stream_id":stream,"status":"started","frames":5,"bytes":3200})).await;
            assert_eq!(started["ok"],true,"{started}");
            #[cfg(target_os = "macos")]
            if stage=="probe" {
                // Actual authenticated WSS framing, VAD and worker IPC. Only the
                // transcript is injected. Hardware still owns the decision.
                let mut packet=b"XBP1".to_vec();
                for word in [7,21,1,0,stream.as_u64().unwrap() as u32,91] {
                    packet.extend(word.to_le_bytes());
                }
                packet.extend(interruption::tests::say());
                socket.send(Message::Binary(packet)).await.unwrap();
                let events=read_until(&mut socket,Duration::from_secs(2),|m|m["event"]=="speech.confirmed").await;
                assert!(events.iter().any(|m|m["event"]=="speech.confirmed" && m["probe_id"]==91 &&
                    m["runtime"]==token && m["stream_id"]==stream),"{events:?}");
                assert!(!events.iter().any(|m|m["event"]=="audio.cancelled" || m["type"]=="error"));
            }
            let finished=send_request(&mut socket,"finished","audio.playback.report",&json!({"runtime":token,"stream_id":stream,"status":"finished","frames":5,"bytes":3200,"sample_position":1600})).await;
            assert_eq!(finished["ok"],true,"{finished}");
            let mut report=segment["payload"].clone();report["runtime"]=token.clone();report["status"]=json!("completed");
            let recorded=send_request(&mut socket,"segment-finished","presentation.segment.report",&report).await;
            assert_eq!(recorded["ok"],true,"{recorded}");
            drop(pcm);
            let mut next=token.clone();next["epoch"]=json!(8);next["turn_id"]=json!(2);
            let fresh=send_request(&mut socket,"normal-followup","audio.begin",&json!({"runtime":next,"stream_id":171,
                "format":"pcm_s16le","sample_rate":16000,"channels":1,"transport":"plain_tcp_v1"})).await;
            assert_eq!(fresh["ok"],true,"normal completion must not be treated as a disconnect: {fresh}");
            let later=read_until(&mut socket,Duration::from_millis(80),|_|false).await;
            assert!(!later.iter().any(|m|m["event"]=="audio.cancelled" || m["type"]=="error"),"{later:?}");
            brain.stop().await.unwrap();
            continue;
        }
        drop(pcm);
        let cancelled=read_until(&mut socket,Duration::from_millis(800),|m|m["event"]=="audio.cancelled").await;
        assert!(cancelled.iter().any(|m|m["event"]=="audio.cancelled" && m["code"]=="plain_audio_disconnected" && m["runtime"]==token && m["stream_id"]==stream),
            "closed media must notify without waiting ten seconds; quick={quick} live={live}: {cancelled:?}");
        let duplicate=send_request(&mut socket,"duplicate-ready","audio.playback.ready",&json!({"runtime":token,"stream_id":stream})).await;
        assert_eq!(duplicate["error"]["code"],"plain_audio_disconnected","{duplicate}");
        let quiet=read_until(&mut socket,Duration::from_millis(80),|_|false).await;
        assert!(!quiet.iter().any(|m|m["event"]=="audio.cancelled"),"no repeated cancellation: {quiet:?}");
        let mut next=token.clone();next["epoch"]=json!(8);next["turn_id"]=json!(2);
        let begin=json!({"runtime":next,"stream_id":171,"format":"pcm_s16le","sample_rate":16000,"channels":1,"transport":"plain_tcp_v1"});
        assert_eq!(send_request(&mut socket,"too-early","audio.begin",&begin).await["error"]["code"],"session_busy",
            "transport failure alone must not manufacture a hardware completion");
        let receipt=send_request(&mut socket,"terminal","audio.playback.report",&json!({"runtime":token,"stream_id":stream,"status":"cancelled","frames":0,"bytes":0})).await;
        assert_eq!(receipt["ok"],true,"the retained lease accepts its actual terminal: {receipt}");
        assert_eq!(send_request(&mut socket,"stop","assistant.cancel",&json!({"runtime":token})).await["ok"],true);
        let fresh=send_request(&mut socket,"fresh","audio.begin",&begin).await;
        assert_eq!(fresh["ok"],true,"next capture must not remain busy: {fresh}");
        assert_ne!(fresh["payload"]["plain_audio"]["key"],config["key"]);
        let late=send_request(&mut socket,"old-ready","audio.playback.ready",&json!({"runtime":token,"stream_id":stream})).await;
        assert_eq!(late["error"]["code"],"audio_playback_stale");
        assert_eq!(send_request(&mut socket,"fresh-stop","assistant.cancel",&json!({"runtime":next})).await["ok"],true);
        brain.stop().await.unwrap();
    }}
    let _=std::fs::remove_dir_all(root);
}
