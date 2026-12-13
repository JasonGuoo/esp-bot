//! One bounded prefix per negotiated live segment. No global registry.
//! A dropped producer (Stop, timeout, JSONL failure) can never produce EOF.
use super::media::{decode_output, MAX_OUTPUT_PCM};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

const PREBUFFER: usize = 12 * 640; // S31 DAC queue, 240 ms
#[derive(Default)]
struct State {
    pcm: Vec<u8>,
    sealed: bool,
    failed: bool,
}
#[derive(Clone)]
pub(super) struct Reader(Arc<Mutex<State>>);
pub(super) struct Writer {
    reader: Reader,
    notify: Option<oneshot::Sender<Reader>>,
}

pub(super) fn open() -> (Writer, oneshot::Receiver<Reader>) {
    let (tx,rx)=oneshot::channel();
    (Writer { reader:Reader(Arc::default()), notify:Some(tx) },rx)
}

impl Writer {
    pub fn push(&mut self, msg:&Value) -> Result<(),String> {
        let raw=msg["pcm"].as_str().filter(|s|s.len()<=12000).ok_or("pcm_block")?;
        let block=STANDARD.decode(raw).map_err(|_|"pcm_encoding")?;
        let mut state=self.reader.0.lock().map_err(|_|"pcm_lock")?;
        if msg["offset"].as_u64()!=Some(state.pcm.len() as u64) || state.sealed ||
            block.is_empty() || state.pcm.len()+block.len()>MAX_OUTPUT_PCM {
            return Err("pcm_order_or_budget".into());
        }
        state.pcm.extend_from_slice(&block);
        if state.pcm.len()>=PREBUFFER && self.notify.is_some() && state.pcm.iter().any(|n|*n!=0) {
            if let Some(tx)=self.notify.take(){let _=tx.send(self.reader.clone());}
        }
        Ok(())
    }
    pub fn finish(&mut self, result:&Value)->Result<(),String>{
        let mut state=self.reader.0.lock().map_err(|_|"pcm_lock")?;
        if state.pcm.is_empty() && result["streaming"]!=true {return Ok(());}
        let pcm=decode_output(result["wav_base64"].as_str().ok_or("pcm_no_asset")?)?;
        if state.pcm!=pcm || state.sealed {return Err("pcm_asset_mismatch".into());}
        state.sealed=true;
        Ok(())
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        if let Ok(mut state)=self.reader.0.lock(){state.failed=!state.sealed;}
    }
}
impl Reader {
    /// Keep one frame until the worker verifies the complete immutable asset.
    pub fn refresh(&self, pcm:&mut Vec<u8>)->Result<bool,()> {
        let state=self.0.lock().map_err(|_|())?;
        if state.failed || pcm.len()>state.pcm.len(){return Err(());}
        pcm.extend_from_slice(&state.pcm[pcm.len()..]);
        Ok(state.sealed)
    }
    pub fn can_send(available:usize, sealed:bool)->bool {
        if sealed {available>0} else {available>640}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn bounded_ordered_audio(){
        let pcm=vec![7;PREBUFFER];
        let (mut writer,mut rx)=open();
        let first=json!({"offset":0,"pcm":STANDARD.encode(&pcm)});
        writer.push(&first).unwrap();
        let reader=rx.try_recv().unwrap();
        assert!(writer.push(&first).is_err());
        let mut received=vec![];
        assert!(!reader.refresh(&mut received).unwrap());
        assert!(!Reader::can_send(640,false));
        assert!(Reader::can_send(641,false));
        writer.push(&json!({"offset":PREBUFFER,"pcm":"AQI="})).unwrap();
        assert!(!reader.refresh(&mut received).unwrap());
        let wav=super::super::media::pcm_wav(&received);
        writer.finish(&json!({"wav_base64":STANDARD.encode(wav)})).unwrap();
        drop(writer);
        assert!(reader.refresh(&mut received).unwrap());
        assert!(Reader::can_send(2,true));
        assert_eq!(received.len(),PREBUFFER+2);
        let (mut cancelled,mut rx)=open();
        cancelled.push(&first).unwrap();
        let reader=rx.try_recv().unwrap();
        assert!(cancelled.finish(&json!({"wav_base64":"invalid"})).is_err());
        drop(cancelled);
        assert!(reader.refresh(&mut vec![]).is_err());
    }
}
