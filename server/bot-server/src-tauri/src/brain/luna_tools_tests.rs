use super::*;
use super::super::{TurnInput,DeviceWork};
use serde_json::{json,Value};
use std::sync::{Arc,Mutex};
use tokio::io::{AsyncBufReadExt,AsyncWriteExt,BufReader};

// Only the upstream app-server is a fixture: the native tool transport, core,
// host dispatcher, journal and gateway below are the production implementations.
pub(crate) fn connector(action:Value)->fast_responder::codex::Connector {
    connector_with_failure(action,false)
}
fn connector_with_failure(action:Value,fail_after_tool:bool)->fast_responder::codex::Connector {
    Arc::new(move || {
        let (client,server)=tokio::io::duplex(65536);let action=action.clone();
        tokio::spawn(async move {
            let (r,mut w)=tokio::io::split(server);let mut lines=BufReader::new(r).lines();let mut turn=String::new();let mut n=0;
            while let Ok(Some(line))=lines.next_line().await {
                let v:Value=serde_json::from_str(&line).unwrap();let id=v["id"].clone();let mut out=vec![];
                match v["method"].as_str().unwrap_or("") {
                    "initialize"=>out.push(json!({"id":id,"result":{}})),
                    "account/read"=>out.push(json!({"id":id,"result":{"requiresOpenaiAuth":false}})),
                    "model/list"=>out.push(json!({"id":id,"result":{"data":[{"id":"gpt-6-luna","displayName":"GPT-6-Luna","defaultReasoningEffort":"low","supportedReasoningEfforts":[{"reasoningEffort":"low"}]}],"nextCursor":null}})),
                    "thread/start"=>{
                        assert_eq!(v["params"]["sandbox"],"read-only");
                        let rules = v["params"]["developerInstructions"].as_str().unwrap();
                        assert!(rules.contains(INSTRUCTIONS));
                        assert!(!rules.contains("正在和家人面对面说话"));
                        assert!(rules.contains("每轮的输入来源以宿主说明为准") && rules.contains("纯文字里描述的声音"));
                        assert!(rules.contains("课本原理") && rules.contains("原生 web 搜索"));
                        assert!(v["params"]["dynamicTools"].as_array().unwrap().iter().any(|t|t["name"]=="xiaodai_control"));
                        out.push(json!({"id":id,"result":{"thread":{"id":"tool-thread"}}}));
                    },
                    "turn/start"=>{
                        n+=1;turn=format!("turn-{n}");
                        out.push(json!({"id":id,"result":{"turn":{"id":turn}}}));
                        out.push(json!({"id":format!("tool-{n}"),"method":"item/tool/call","params":{"threadId":"tool-thread","turnId":turn,"callId":format!("call-{n}"),"tool":"xiaodai_control","arguments":action}}));
                    },
                    "turn/interrupt"=>{
                        out.push(json!({"id":id,"result":{}}));
                        out.push(json!({"method":"turn/completed","params":{"threadId":"tool-thread","turn":{"id":turn,"status":"interrupted"}}}));
                    },
                    "" if id.as_str().is_some_and(|s|s.starts_with("tool-"))=>{
                        if fail_after_tool {
                            out.push(json!({"method":"turn/completed","params":{"threadId":"tool-thread","turn":{"id":turn,"status":"failed","error":{"message":"upstream lost after tool receipt"}}}}));
                        } else {
                        out.push(json!({"method":"item/completed","params":{"threadId":"tool-thread","turnId":turn,"item":{"id":"answer","type":"agentMessage","text":"收到执行器的回执了。"}}}));
                        out.push(json!({"method":"turn/completed","params":{"threadId":"tool-thread","turn":{"id":turn,"status":"completed"}}}));
                        }
                    },
                    _=>{},
                }
                for v in out {if w.write_all(format!("{v}\n").as_bytes()).await.is_err(){return;}}
            }
        });
        let(r,w)=tokio::io::split(client);Ok((Box::pin(r),Box::pin(w)))
    })
}

#[tokio::test]
async fn stale_goodbye_proposal_cannot_close_a_new_question() {
    for text in ["我折的纸飞机总是往左转，怎么办？","我折的纸飞机总是往左转怎么办","按刚才说的办吧","先别说再见"] {
        let dir=std::env::temp_dir().join(format!("xiaodai-stale-end-{}",uuid::Uuid::new_v4()));
        let events=Arc::new(Mutex::new(Vec::<Value>::new()));
        let seen=events.clone();
        let brain=Brain::new(dir.clone(),None,Arc::new(move|e|seen.lock().unwrap().push(e))).unwrap();
        brain.accepting.store(true,std::sync::atomic::Ordering::Release);
        brain.fast.use_codex_connector(connector(json!({"capability_id":"device.end_conversation","parameters":{}})));
        let input:TurnInput=serde_json::from_value(json!({"turn_id":"still-talking","conversation_id":"new-activation","text":text,"speak":false})).unwrap();
        let result=tokio::time::timeout(std::time::Duration::from_secs(8),brain.turn_with(input,false,DeviceWork{
            device_id:Some("bot".into()),sleep_supported:true,..Default::default()})).await.unwrap().unwrap();
        assert_eq!(result.device_control,None,"{text}");
        assert!(events.lock().unwrap().iter().any(|e| e["kind"]=="assistant.receipt" &&
            e.to_string().contains("current_turn_not_farewell")));
        assert!(result.scene.speech.contains("收到执行器的回执了"));
        brain.stop().await.unwrap();
        drop(brain);
        let _=std::fs::remove_dir_all(dir);
    }
}

#[tokio::test]
async fn tool_scope_and_parameters_are_checked(){
    let cases=[
        (json!({"capability_id":"device.sleep","parameters":{}}),true,true,Some(DeviceControl::Sleep)),
        (json!({"capability_id":"device.end_conversation","parameters":{}}),true,false,Some(DeviceControl::EndConversation)),
        (json!({"capability_id":"device.sleep","parameters":{}}),false,true,None),
        (json!({"capability_id":"device.sleep","parameters":{}}),true,false,None),
        (json!({"capability_id":"device.sleep","parameters":{"device_id":"other"}}),true,true,None),
        (json!({"capability_id":"device.sleep","parameters":{},"target_handle":"other"}),true,true,None),
        (json!({"capability_id":"device.volume","parameters":{"volume":99}}),true,true,None),
        (json!({"capability_id":"device.volume","parameters":{"volume":-1}}),true,true,None),
        (json!({"capability_id":"device.shutdown","parameters":{}}),true,true,None),
    ];
    for (action,device,supported,expected) in cases {
        let dir=std::env::temp_dir().join(format!("xiaodai-tools-{}",uuid::Uuid::new_v4()));
        let events=Arc::new(Mutex::new(Vec::<Value>::new()));let seen=events.clone();
        let brain=Brain::new(dir.clone(),None,Arc::new(move|e|seen.lock().unwrap().push(e))).unwrap();
        brain.accepting.store(true,std::sync::atomic::Ordering::Release);
        brain.fast.use_codex_connector(connector(action.clone()));
        let text=if expected==Some(DeviceControl::EndConversation) {"好了，先不聊了，下回再见。"} else {"按刚才说的办吧"};
        let input:TurnInput=serde_json::from_value(json!({"turn_id":"tools-test","conversation_id":"tools-activation","text":text,"speak":false})).unwrap();
        let result=tokio::time::timeout(std::time::Duration::from_secs(8),brain.turn_with(input,false,DeviceWork{
            device_id:device.then(||"bot".into()),sleep_supported:supported,..Default::default()})).await.unwrap().unwrap();
        assert_eq!(result.device_control,expected,"{action}");
        assert!(events.lock().unwrap().iter().any(|e|e["kind"]=="assistant.receipt"),"native tool never reached the dispatcher");
        assert!(result.audio.is_none());
        brain.stop().await.unwrap();drop(brain);let _=std::fs::remove_dir_all(dir);
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentCase {
    id:String,input:String,control:Option<String>,search:bool,mutation:Option<String>,
    required_tool:Option<String>,required_error:Option<String>,expected_active_reminders:usize,review:String,
}

#[tokio::test]
#[ignore="real Luna and native web search; run tools/sim-bot intents and review evidence"]
async fn live_luna_semantic_tools(){
    let dir=std::env::temp_dir().join(format!("xiaodai-intents-{}",uuid::Uuid::new_v4()));
    let events=Arc::new(Mutex::new(Vec::<Value>::new()));let seen=events.clone();
    let brain=Brain::new(dir.clone(),None,Arc::new(move|e|seen.lock().unwrap().push(e))).unwrap();
    brain.accepting.store(true,std::sync::atomic::Ordering::Release);
    let cases:Vec<IntentCase>=serde_json::from_str(include_str!("../../../../../tests/regression/luna/dialogue.json")).unwrap();
    let mut report=Vec::new();let mut failures=0;
    for (i,case) in cases.into_iter().enumerate(){
        let text=case.input.as_str();let search=case.search;
        let expected=match case.control.as_deref(){Some("sleep")=>Some(DeviceControl::Sleep),Some("end")=>Some(DeviceControl::EndConversation),None=>None,_=>panic!("invalid expected control")};
        let before=serde_json::to_value(brain.memory.reminders(100).unwrap()).unwrap();
        let start=std::time::Instant::now();let from=events.lock().unwrap().len();
        let input:TurnInput=serde_json::from_value(json!({"turn_id":format!("intent-{i}"),"conversation_id":"intent-activation","text":text,"speak":false})).unwrap();
        let result=tokio::time::timeout(std::time::Duration::from_secs(90),brain.turn_with(input,false,DeviceWork{device_id:Some("sim-intent-bot".into()),sleep_supported:true,..Default::default()})).await;
        let evidence=events.lock().unwrap()[from..].iter().filter(|e|e["kind"]=="brain.search"||e["kind"]=="assistant.receipt").cloned().collect::<Vec<_>>();
        let row=match result {
            Ok(Ok(output))=>{
                let writes=evidence.iter().filter(|e|{
                    let r=&e["payload"]["receipt"];
                    r["action"].as_str().is_some() || (r["stage"]=="applied" && ["reminder.create","reminder.cancel"].contains(&r["capability_id"].as_str().unwrap_or(""))) || r["stage"]=="pending"
                }).collect::<Vec<_>>();
                let expected_mutation=case.mutation.as_deref();
                let effects_ok=if let Some(id)=expected_mutation {writes.len()==1 && writes[0]["payload"]["receipt"]["capability_id"]==id}
                    else if expected.is_some(){writes.len()==1}else{writes.is_empty()};
                let reminders=brain.memory.reminders(100).unwrap();
                let active_reminders=reminders.iter().filter(|r|r.state=="pending").count();
                let tool_ok=case.required_tool.as_deref().map_or(true,|id|evidence.iter().any(|e| e["payload"]["receipt"]["capability_id"]==id));
                let error_ok=case.required_error.as_deref().map_or(true,|code|evidence.iter().any(|e|e["payload"]["receipt"]["code"]==code));
                let storage_ok=expected_mutation.is_some() || before==serde_json::to_value(&reminders).unwrap();
                let passed=effects_ok && tool_ok && error_ok && storage_ok && active_reminders==case.expected_active_reminders && !output.scene.speech.trim().is_empty() && output.device_control==expected && (!search||evidence.iter().any(|e|e["payload"]["phase"]=="completed"));
                if !passed{failures+=1;}
                json!({"id":case.id,"review_criteria":case.review,"semantic_review":"pending","active_reminders":active_reminders,"expected_active_reminders":case.expected_active_reminders,"required_tool":case.required_tool,"required_tool_observed":tool_ok,"required_error":case.required_error,"required_error_observed":error_ok,"storage_unchanged_when_required":storage_ok,"reminders":reminders,"input":text,"speech":output.scene.speech,"control":format!("{:?}",output.device_control),"expected_control":format!("{expected:?}"),"expected_mutation":expected_mutation,"cards":output.scene.cards,"search_required":search,"evidence":evidence,"automatic_pass":passed,"elapsed_ms":start.elapsed().as_millis()})},
            other=>{failures+=1;json!({"input":text,"error":format!("{other:?}"),"evidence":evidence,"automatic_pass":false})},
        };
        println!("{}",row);report.push(row);
        std::fs::write(std::env::var_os("XIAODAI_INTENT_REPORT").expect("private report path"),serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    brain.stop().await.unwrap();drop(brain);let _=std::fs::remove_dir_all(dir);
    assert_eq!(failures,0,"semantic action/search checks failed; inspect the saved real responses");
}

fn scope(brain:&Brain,id:&str)->Scope {
    let r=brain.memory.journal_input(&crate::memory::JournalInput{turn_id:id.into(),activation_id:"activation".into(),utterance_id:None,
        text:"按我们刚才商量的安排吧".into(),occurred_at_ms:crate::time::now_ms() as i64,input_kind:"text".into(),speaker_person_id:None,private_profile_id:None,allow_cloud:false,metadata:json!({})}).unwrap();
    let (cancelled,_)=tokio::sync::watch::channel(false);
    brain.active.lock().unwrap().insert(id.into(),super::super::ActiveTurn{id:id.into(),conversation_id:"activation".into(),cancelled});
    Scope{device:None,sleep_supported:false,activation:"activation".into(),context:TrustedActionContext{request_id:id.into(),service_epoch:brain.assistant.service_epoch.clone(),
        source:super::super::contracts::SourceRef{household_id:r.household_id,daily_conversation_id:r.daily_conversation_id,episode_id:r.episode_id,
            conversation_turn_id:r.conversation_turn_id,utterance_id:r.utterance_id,source_revision:r.source_revision},private_profile_id:None,
        policy_epoch:r.policy_revision,snapshot_version:1,catalog_version:1,foreground:None,operation:None,output_lease_id:None}}
}

#[tokio::test]
async fn contextual_reminders_keep_receipts_scope_and_cancellation_fences(){
    let dir=std::env::temp_dir().join(format!("xiaodai-native-reminders-{}",uuid::Uuid::new_v4()));
    let brain=Brain::new(dir.clone(),None,Arc::new(|_|{})).unwrap();brain.accepting.store(true,std::sync::atomic::Ordering::Release);
    let create=json!({"capability_id":"reminder.create","parameters":{"text":"喝水","after_seconds":600}});
    let first=scope(&brain,"create");
    let (receipt,_)=execute(&brain,&first,"xiaodai_control",create.clone(),"按我们刚才商量的安排吧").await;
    assert_eq!(receipt["stage"],"applied","{receipt}");
    let (retry,_)=execute(&brain,&first,"xiaodai_control",create.clone(),"就按那个办").await;
    assert_eq!(retry["operation_id"],receipt["operation_id"]);assert_eq!(brain.memory.reminders(10).unwrap().len(),1);
    let target=format!("reminder:{}",receipt["result"]["reminder_id"].as_str().unwrap());
    let second=scope(&brain,"cancel");
    let (cancelled,_)=execute(&brain,&second,"xiaodai_control",json!({"capability_id":"reminder.cancel","parameters":{},"target_handle":target}),"刚才那个不用啦").await;
    assert_eq!(cancelled["stage"],"applied","{cancelled}");assert_eq!(brain.memory.reminders(10).unwrap()[0].state,"cancelled");
    for (i,args) in [json!({"text":"水","after_seconds":0}),json!({"text":"水","after_seconds":-1}),json!({"text":"水","after_seconds":999999999}),json!({"text":"水","after_seconds":10,"guardian":true})].into_iter().enumerate(){
        let invalid=scope(&brain,&format!("invalid-{i}"));
        let (r,_)=execute(&brain,&invalid,"xiaodai_control",json!({"capability_id":"reminder.create","parameters":args}),"就按那个办").await;
        assert_eq!(r["stage"],"failed","{r}");
    }
    for id in ["cancelled","replaced","retired"]{
        let pending=scope(&brain,id);
        match id {
            "cancelled"=>{brain.cancel(Some(id)).await.unwrap();},
            "replaced"=>{brain.active.lock().unwrap().get_mut(id).unwrap().conversation_id="next-activation".into();},
            _=>{brain.active.lock().unwrap().remove(id);},
        }
        let (r,_)=execute(&brain,&pending,"xiaodai_control",create.clone(),"按那个办").await;
        assert_eq!(r["code"],"activation_expired","{r}");
    }
    assert_eq!(brain.memory.reminders(10).unwrap().len(),1);
    brain.active.lock().unwrap().clear();brain.stop().await.unwrap();drop(brain);let _=std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn tool_effect_is_not_replayed_through_fallback_after_luna_fails(){
    let dir=std::env::temp_dir().join(format!("xiaodai-tool-failure-{}",uuid::Uuid::new_v4()));
    let brain=Brain::new(dir.clone(),None,Arc::new(|_|{})).unwrap();brain.accepting.store(true,std::sync::atomic::Ordering::Release);
    brain.fast.use_codex_connector(connector_with_failure(json!({"capability_id":"reminder.create","parameters":{"text":"浇花","after_seconds":600}}),true));
    let input:TurnInput=serde_json::from_value(json!({"turn_id":"effect-then-failure","conversation_id":"activation","text":"十分钟后叫我浇花","speak":false})).unwrap();
    let output=tokio::time::timeout(std::time::Duration::from_secs(8),brain.turn_with(input,false,DeviceWork::default())).await.unwrap().unwrap();
    assert_eq!(output.provider_id,super::super::fast_core::PROVIDER_ID);
    assert!(output.scene.speech.contains("不重复操作"));assert_eq!(output.device_outcome,"partial");
    assert_eq!(brain.memory.reminders(10).unwrap().len(),1);
    brain.stop().await.unwrap();drop(brain);let _=std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn native_tool_receipts_are_retained_across_successive_turns(){
    let dir=std::env::temp_dir().join(format!("xiaodai-tool-receipts-{}",uuid::Uuid::new_v4()));
    let brain=Brain::new(dir.clone(),None,Arc::new(|_|{})).unwrap();brain.accepting.store(true,std::sync::atomic::Ordering::Release);
    brain.fast.use_codex_connector(connector(json!({"capability_id":"clock.now","parameters":{}})));
    let mut keys=std::collections::HashSet::new();
    for i in 0..5 {
        let id=format!("clock-{i}");
        let input:TurnInput=serde_json::from_value(json!({"turn_id":id,"conversation_id":"activation","text":"再告诉我一次时间","speak":false})).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8),brain.turn_with(input,false,DeviceWork::default())).await.unwrap().unwrap();
        let source=brain.memory.household_source(&id).unwrap();
        let receipts=source["receipts"].as_array().unwrap().iter().filter(|r|r["kind"]=="luna_tool").collect::<Vec<_>>();
        assert_eq!(receipts.len(),1,"turn {i} lost its tool receipt");
        assert_eq!(receipts[0]["payload"]["stage"],"read_result");assert!(keys.insert(receipts[0]["event_key"].as_str().unwrap().to_owned()));
    }
    brain.stop().await.unwrap();drop(brain);let _=std::fs::remove_dir_all(dir);
}
