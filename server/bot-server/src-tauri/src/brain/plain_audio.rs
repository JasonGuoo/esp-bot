//! Per-turn LAN audio socket. PCM is deliberately plaintext; a short-lived
//! HMAC key delivered over the authenticated WSS control connection protects
//! frame integrity without disclosing the reusable device credential.
use std::{net::{IpAddr, SocketAddr}, time::Duration};
use ring::{hmac, rand::{SecureRandom, SystemRandom}};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener,
    sync::{mpsc, watch}, task::JoinHandle, time::timeout};
use zeroize::Zeroizing;

const MAX_FRAME: usize = 2048;
const MAC_LEN: usize = 32;

pub enum Input { Frame(Vec<u8>), Closed }
pub enum Output { Frame(Vec<u8>), Finish { stream:u32, frames:u32 } }

pub struct PlainAudio {
    pub host: String,
    pub port: u16,
    pub key_hex: Zeroizing<String>,
    pub incoming: mpsc::Receiver<Input>,
    pub outgoing: mpsc::Sender<Output>,
    written_finish: watch::Receiver<Option<u32>>,
    task: JoinHandle<()>,
}

impl PlainAudio {
    /// Socket completion is distinct from queue admission and hardware playback.
    /// Some peers close PCM after E, before their WSS hardware receipt arrives.
    pub fn finish_written(&self, stream:u32)->bool {
        *self.written_finish.borrow()==Some(stream)
    }
}

impl Drop for PlainAudio { fn drop(&mut self) { self.task.abort(); } }

/// Backpressure is a retryable tick, not a wait in the control loop. Reserve
/// the last PCM frame and its end marker atomically so neither can be lost.
pub(super) fn try_output(tx:&mpsc::Sender<Output>,data:Vec<u8>,finish:Option<(u32,u32)>)->Result<bool,String> {
    let count=if finish.is_some(){2}else{1};
    match tx.try_reserve_many(count) {
        Ok(mut permits)=>{
            permits.next().expect("reserved PCM frame").send(Output::Frame(data));
            if let Some((stream,frames))=finish {
                permits.next().expect("reserved stream end").send(Output::Finish{stream,frames});
            }
            Ok(true)
        },
        Err(mpsc::error::TrySendError::Full(_))=>Ok(false),
        Err(mpsc::error::TrySendError::Closed(_))=>Err("plain_audio_disconnected".into()),
    }
}

fn frame(key:&hmac::Key, kind:u8, payload:&[u8])->Vec<u8> {
    let mut body=Vec::with_capacity(1+payload.len()+MAC_LEN);
    body.push(kind);body.extend_from_slice(payload);
    let tag=hmac::sign(key,&body);
    body.extend_from_slice(tag.as_ref());
    let mut wire=Vec::with_capacity(4+body.len());
    wire.extend_from_slice(&(body.len() as u32).to_be_bytes());
    wire.extend_from_slice(&body);
    wire
}

/// Both WSS control and PCM make small writes on a deadline. Preserve the
/// connection if the platform cannot change this optional TCP optimization.
pub(super) fn tune_voice_socket(stream: &tokio::net::TcpStream) {
    if let Err(error) = stream.set_nodelay(true) {
        eprintln!("voice TCP_NODELAY unavailable: {error}");
    }
}

pub async fn start(local:IpAddr, peer:IpAddr)->Result<PlainAudio,String> {
    if !local.is_ipv4() || !peer.is_ipv4() {return Err("plain_audio_requires_ipv4".into());}
    let listener=TcpListener::bind(SocketAddr::new(local,0)).await.map_err(|_|"plain_audio_bind_failed")?;
    let address=listener.local_addr().map_err(|_|"plain_audio_bind_failed")?;
    let mut secret=Zeroizing::new([0u8;32]);
    SystemRandom::new().fill(secret.as_mut()).map_err(|_|"plain_audio_random_failed")?;
    let key=hmac::Key::new(hmac::HMAC_SHA256,secret.as_ref());
    let key_hex=Zeroizing::new(secret.iter().map(|b|format!("{b:02x}")).collect::<String>());
    let (input_tx,incoming)=mpsc::channel::<Input>(128);
    let (outgoing,output_rx)=mpsc::channel::<Output>(32);
    let (finish_tx,written_finish)=watch::channel(None);
    let task=tokio::spawn(async move {
        let accepted=timeout(Duration::from_secs(10),listener.accept()).await;
        let Ok(Ok((stream,address)))=accepted else {let _=input_tx.send(Input::Closed).await;return};
        if address.ip()!=peer {let _=input_tx.send(Input::Closed).await;return;}
        tune_voice_socket(&stream);
        let (mut read,write)=stream.into_split();
        let read_key=key.clone();
        let reader=async move {
            loop {
                let mut len=[0u8;4];
                if read.read_exact(&mut len).await.is_err(){break;}
                let len=u32::from_be_bytes(len) as usize;
                if !(1+MAC_LEN..=MAX_FRAME).contains(&len){break;}
                let mut body=vec![0u8;len];
                if read.read_exact(&mut body).await.is_err(){break;}
                let split=len-MAC_LEN;
                if body[0]!=b'I' || hmac::verify(&read_key,&body[..split],&body[split..]).is_err(){break;}
                if input_tx.send(Input::Frame(body[1..split].to_vec())).await.is_err(){return;}
            }
            let _=input_tx.send(Input::Closed).await;
        };
        let writer=write_output(write,output_rx,key,finish_tx);
        // Both halves live inside this one task. Dropping the WSS session
        // aborts this task and closes both halves immediately.
        tokio::select! {_=reader=>{},_=writer=>{}}
    });
    Ok(PlainAudio {host:address.ip().to_string(),port:address.port(),key_hex,incoming,outgoing,written_finish,task})
}

// Shared by the TCP task and bounded-I/O regressions; a queued end marker is
// only published as written after write_all has successfully completed.
async fn write_output<W: tokio::io::AsyncWrite + Unpin>(mut write:W,mut output_rx:mpsc::Receiver<Output>,
    key:hmac::Key,finish_tx:watch::Sender<Option<u32>>) {
    while let Some(output)=output_rx.recv().await {
        let finish=match &output {Output::Finish{stream,..}=>Some(*stream),_=>None};
        let (kind,payload)=match output {
            Output::Frame(data)=>(b'O',data),
            Output::Finish{stream,frames}=>{
                let mut data=Vec::with_capacity(8);
                data.extend_from_slice(&stream.to_le_bytes());
                data.extend_from_slice(&frames.to_le_bytes());
                (b'E',data)
            }
        };
        let bytes=frame(&key,kind,&payload);
        if timeout(Duration::from_secs(2),write.write_all(&bytes)).await.ok().and_then(Result::ok).is_none(){break;}
        if let Some(stream)=finish {finish_tx.send_replace(Some(stream));}
        // E terminates one stream, not this activation transport.
        // The owner drops PlainAudio after the final segment or cancellation.
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn voice_socket_sends_small_writes_without_nagle() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut peer = tokio::net::TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (mut socket, _) = listener.accept().await.unwrap();
        socket.set_nodelay(false).unwrap();
        tune_voice_socket(&socket);
        assert!(socket.nodelay().unwrap());
        socket.write_all(b"A").await.unwrap();
        socket.write_all(b"B").await.unwrap();
        let mut buf = [0; 2];
        timeout(Duration::from_secs(1), peer.read_exact(&mut buf)).await.unwrap().unwrap();
        assert_eq!(&buf, b"AB");
    }
    #[tokio::test]
    async fn full_output_queue_keeps_the_final_frame_and_end_together() {
        let (tx,mut rx)=mpsc::channel(2);
        tx.try_send(Output::Frame(vec![1])).unwrap_or_else(|_|panic!("empty queue"));
        assert!(!try_output(&tx,vec![2],Some((7,2))).unwrap());
        assert_eq!(rx.len(),1,"a failed reservation must not enqueue half of the final pair");
        assert!(matches!(rx.recv().await,Some(Output::Frame(data)) if data==vec![1]));
        assert!(try_output(&tx,vec![2],Some((7,2))).unwrap());
        assert!(matches!(rx.recv().await,Some(Output::Frame(data)) if data==vec![2]));
        assert!(matches!(rx.recv().await,Some(Output::Finish{stream:7,frames:2})));
        drop(rx);
        assert_eq!(try_output(&tx,vec![3],None).unwrap_err(),"plain_audio_disconnected");
    }
    #[tokio::test]
    async fn queued_final_pair_does_not_claim_end_written_when_socket_fails() {
        let (writer,mut peer)=tokio::io::duplex(8);
        let (tx,rx)=mpsc::channel(2);
        let (finish_tx,finish_rx)=watch::channel(None);
        let task=tokio::spawn(write_output(writer,rx,hmac::Key::new(hmac::HMAC_SHA256,b"test"),finish_tx));
        assert!(try_output(&tx,vec![1;640],Some((7,1))).unwrap());
        let mut first=[0;1];peer.read_exact(&mut first).await.unwrap();
        assert_eq!(*finish_rx.borrow(),None,"queue admission cannot claim wire completion");
        drop(peer);
        timeout(Duration::from_millis(800),tx.closed()).await.expect("writer loss must wake the owner even after final enqueue");
        task.await.unwrap();
        assert_eq!(*finish_rx.borrow(),None,"failed final frame must not mark E as written");
    }

    #[test]
    fn plain_audio_authenticates_frame_and_direction() {
        let key=hmac::Key::new(hmac::HMAC_SHA256,b"temporary test key");
        let mut encoded=frame(&key,b'I',b"pcm");
        assert!(hmac::verify(&key,&encoded[4..8],&encoded[8..]).is_ok());
        encoded[4]=b'O';
        assert!(hmac::verify(&key,&encoded[4..8],&encoded[8..]).is_err());
    }
    #[tokio::test]
    async fn local_tcp_transports_plain_pcm_and_rejects_tampering() {
        let local:IpAddr="127.0.0.1".parse().unwrap();
        let mut transport=start(local,local).await.unwrap();
        let secret=(0..32).map(|i|u8::from_str_radix(&transport.key_hex[2*i..2*i+2],16).unwrap()).collect::<Vec<_>>();
        let key=hmac::Key::new(hmac::HMAC_SHA256,&secret);
        let mut client=tokio::net::TcpStream::connect((local,transport.port)).await.unwrap();
        let wire=frame(&key,b'I',b"synthetic-pcm");
        client.write_all(&wire[..3]).await.unwrap();
        client.write_all(&wire[3..]).await.unwrap();
        let incoming=timeout(Duration::from_secs(2),transport.incoming.recv()).await.unwrap();
        assert!(matches!(incoming,Some(Input::Frame(ref data)) if data==b"synthetic-pcm"));
        transport.outgoing.send(Output::Frame(b"synthetic-reply".to_vec())).await.unwrap();
        let mut len=[0u8;4];client.read_exact(&mut len).await.unwrap();
        let mut reply=vec![0;u32::from_be_bytes(len) as usize];client.read_exact(&mut reply).await.unwrap();
        let split=reply.len()-MAC_LEN;
        assert_eq!(&reply[..split],b"Osynthetic-reply");
        assert!(hmac::verify(&key,&reply[..split],&reply[split..]).is_ok());
        transport.outgoing.send(Output::Finish{stream:7,frames:1}).await.unwrap();
        client.read_exact(&mut len).await.unwrap();
        let mut end=vec![0;u32::from_be_bytes(len) as usize];client.read_exact(&mut end).await.unwrap();
        assert_eq!(end[0],b'E');
        assert!(transport.finish_written(7));
        assert!(!transport.finish_written(8),"old segment completion cannot authorize a new stream");
        let mut invalid=frame(&key,b'I',b"synthetic-pcm");invalid[6]^=1;
        client.write_all(&invalid).await.unwrap();
        assert!(matches!(timeout(Duration::from_secs(2),transport.incoming.recv()).await.unwrap(),Some(Input::Closed)));
    }
}
