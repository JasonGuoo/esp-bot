//! A bounded native tool request. Dropping or cancelling a request rejects it;
//! the model never receives an execution success without a host response.
use serde::Serialize;
use serde_json::{json,Value};
use std::sync::{Arc,Mutex};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Clone,Serialize)]
pub struct ToolRequest {
    pub call_id:String,
    pub name:String,
    pub arguments:Value,
    #[serde(skip)]
    reply:Arc<Reply>,
}
impl std::fmt::Debug for ToolRequest {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("ToolRequest").field("name",&self.name).field("call_id",&self.call_id).finish()
    }
}
struct Reply { target:Mutex<Option<(mpsc::Sender<String>,Value)>>,cancel:CancellationToken }
impl Reply {
    fn send(&self,result:Value,success:bool)->bool {
        let Ok(mut slot)=self.target.lock() else{return false};
        let Some((out,id))=slot.take() else{return false};
        let cancelled=self.cancel.is_cancelled();
        let result=if cancelled{json!({"stage":"cancelled"})}else{result};
        if out.try_send(json!({"id":id,"result":{"contentItems":[{"type":"inputText","text":result.to_string()}],"success":success&&!cancelled}}).to_string()).is_err() {
            // A full outgoing queue cannot silently strand the native tool.
            self.cancel.cancel();
            return false;
        }
        !cancelled
    }
}
impl Drop for Reply { fn drop(&mut self){self.send(json!({"stage":"unavailable","code":"tool_request_dropped"}),false);} }
impl ToolRequest {
    pub(crate) fn new(p:&Value,id:Value,out:mpsc::Sender<String>,cancel:CancellationToken)->Self {
        Self{call_id:p["callId"].as_str().unwrap_or("").into(),name:p["tool"].as_str().unwrap_or("").into(),arguments:p["arguments"].clone(),
            reply:Arc::new(Reply{target:Mutex::new(Some((out,id))),cancel})}
    }
    pub fn is_cancelled(&self)->bool {self.reply.cancel.is_cancelled()}
    pub fn respond(self,result:Value,success:bool)->bool {self.reply.send(result,success)}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn tool_reply_is_single_use_and_cancellation_cannot_report_success(){
        let(out,mut rx)=mpsc::channel(8);let cancel=CancellationToken::new();
        let p=json!({"callId":"c1","tool":"control","arguments":{}});
        let call=ToolRequest::new(&p,json!(1),out.clone(),cancel.clone());let duplicate=call.clone();
        assert!(call.respond(json!({"stage":"applied"}),true));
        assert!(!duplicate.respond(json!({"stage":"applied"}),true));
        let reply:Value=serde_json::from_str(&rx.recv().await.unwrap()).unwrap();assert_eq!(reply["result"]["success"],true);
        assert!(rx.try_recv().is_err());
        let stale=ToolRequest::new(&p,json!(2),out.clone(),cancel.clone());cancel.cancel();
        assert!(!stale.respond(json!({"stage":"applied"}),true));
        let reply:Value=serde_json::from_str(&rx.recv().await.unwrap()).unwrap();assert_eq!(reply["result"]["success"],false);assert!(!reply.to_string().contains("applied"));
        let (full,_rx)=mpsc::channel(1);full.try_send("occupied".into()).unwrap();
        let overflow=CancellationToken::new();
        assert!(!ToolRequest::new(&p,json!(4),full,overflow.clone()).respond(json!({"stage":"applied"}),true));
        assert!(overflow.is_cancelled());
        drop(ToolRequest::new(&p,json!(3),out,CancellationToken::new()));
        let reply:Value=serde_json::from_str(&rx.recv().await.unwrap()).unwrap();assert_eq!(reply["result"]["success"],false);
    }
}
