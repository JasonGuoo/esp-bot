//! Only an authenticated, already speaking presentation may request a check.
//! The probe is neither a user turn nor permission to cancel anything on Mac.
use super::{media, Playback, RuntimeToken};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::time::{Duration, Instant};
use tokio::time::timeout;

pub(super) const MAGIC: &[u8; 4] = b"XBP1";
const LIMIT: Duration = Duration::from_millis(600);

#[derive(Clone, Copy)]
pub(super) struct Probe {
    pub token: RuntimeToken,
    pub stream: u32,
    pub id: u32,
    fence: u64,
    received: Instant,
}

impl Probe {
    fn current(self, clip: &Playback, fence: u64) -> bool {
        self.fence == fence
            && self.received.elapsed() < LIMIT
            && clip.current(self.token, self.stream)
            && clip.hardware_receipts
            && clip.ready
            && clip.hardware_started
            && !clip.transport_failed
            && !clip.expired()
    }

    pub fn result(self, clip: Option<&Playback>, fence: u64) -> Option<String> {
        let clip = clip?;
        (clip.probe_started && self.current(clip, fence)).then(|| {
            serde_json::json!({
                "v":3, "type":"event", "event":"speech.confirmed", "runtime":self.token,
                "stream_id":self.stream, "probe_id":self.id
            })
            .to_string()
        })
    }

    pub fn admit(bytes: &[u8], clip: &mut Playback, fence: u64) -> Option<Self> {
        if clip.probe_started
            || !bytes.starts_with(MAGIC)
            || bytes.len() % 2 != 0
            || !(28 + 16000..=28 + 38400).contains(&bytes.len())
        {
            return None;
        }
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let probe = Self {
            token: RuntimeToken {
                epoch: word(4),
                session_id: word(8),
                turn_id: word(12),
                focus_generation: word(16),
            },
            stream: word(20),
            id: word(24),
            fence,
            received: Instant::now(),
        };
        if probe.id == 0 || !probe.current(clip, fence) {
            return None;
        }
        clip.probe_started = true;
        Some(probe)
    }

    pub async fn check(
        self,
        worker: &super::super::ModelWorker,
        packet: Vec<u8>,
        spoken: String,
    ) -> Option<Self> {
        let pcm = &packet[28..];
        if !sustained_voice(pcm) {
            return None;
        }
        let wav = STANDARD.encode(media::pcm_wav(pcm));
        let remaining = LIMIT.checked_sub(self.received.elapsed())?;
        let result = timeout(remaining, worker.transcribe_if_idle(wav))
            .await
            .ok()?
            .ok()?;
        sentence(result["text"].as_str()?, &spoken).then_some(self)
    }
}

// 16 kHz mono, one detector per probe. Do not accumulate unrelated key clicks.
fn sustained_voice(pcm: &[u8]) -> bool {
    speech_run(pcm, 15)
}

pub(in crate::brain) fn speech_run(pcm: &[u8], minimum: usize) -> bool {
    let mut vad = earshot::Detector::default_boxed();
    let mut frame = [0i16; 256];
    let mut run = 0;
    for block in pcm.chunks_exact(512) {
        for (sample, pair) in frame.iter_mut().zip(block.chunks_exact(2)) {
            *sample = i16::from_le_bytes([pair[0], pair[1]]);
        }
        if vad.predict_i16(&frame) > 0.65 {
            run += 1;
            if run >= minimum {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

fn sentence(text: &str, spoken: &str) -> bool {
    let normalize = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let echo = normalize(spoken);
    let words = normalize(text);
    if echo.is_empty() || words.is_empty() || echo.contains(&words) || words.contains(&echo) {
        return false;
    }
    let meaningful = words.trim_matches(['嗯', '呃', '啊', '哦', '唔', '诶', '哎', '哈']);
    if matches!(
        meaningful,
        "停" | "停下" | "停止" | "别说了" | "等一下" | "先停一下" | "stop"
    ) {
        return true;
    }
    // ASR can punctuate a cut-off subject or an unfinished request.
    if matches!(meaningful, "我想" | "我想问" | "我想问一" | "我有个" | "能不能帮我")
        || meaningful.chars().count() < 4
        || meaningful
            .chars()
            .all(|c| Some(c) == meaningful.chars().next())
        || matches!(
            meaningful,
            "感谢观看" | "谢谢观看" | "谢谢大家" | "thankyouforwatching"
        )
        || text.trim().ends_with("...")
        || text.trim().ends_with('…')
    {
        return false;
    }
    let chars: Vec<_> = meaningful.chars().collect();
    if chars
        .windows(3)
        .any(|w| echo.contains(&w.iter().collect::<String>()))
    {
        return false;
    }
    // Prefer missing a fragment to silencing a reply on an ASR partial.
    meaningful.ends_with(['吗', '呢', '吧', '了', '呀'])
        || text.trim().ends_with(['。', '？', '！', '?', '!', '.'])
}

#[cfg(test)]
pub(in crate::brain) mod tests {
    use super::*;

    fn playing() -> Playback {
        Playback {
            stream:None,
            token: RuntimeToken {
                epoch: 7,
                session_id: 21,
                turn_id: 1,
                focus_generation: 0,
            },
            stream_id: 120,
            turn_id: "reply".into(),
            pcm: vec![0; 64000],
            offset: 6400,
            sequence: 10,
            probe_started: false,
            hardware_receipts: true,
            ready: true,
            hardware_started: true,
            transport_failed: false,
            sent_complete: false,
            created: Instant::now(),
            ready_at: Some(Instant::now()),
            ready_timeout: Duration::from_secs(5),
        }
    }

    fn packet(pcm: &[u8]) -> Vec<u8> {
        let mut p = MAGIC.to_vec();
        for word in [7u32, 21, 1, 0, 120, 9] {
            p.extend(word.to_le_bytes());
        }
        p.extend(pcm);
        p
    }

    #[test]
    fn speech_probe_rejects_keys_echo_and_incomplete_input() {
        let mut clicks = vec![0u8; 32000];
        let mut seed = 5u32;
        for i in 0..16000 {
            if i % 1536 < 96 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                clicks[i * 2..i * 2 + 2]
                    .copy_from_slice(&((seed >> 18) as i16 - 8192).to_le_bytes());
            }
        }
        assert!(!sustained_voice(&clicks));
        assert!(!sustained_voice(&[0; 32000]));
        let spoken = "小企鹅沿着冰面找帽子。";
        for text in [
            "",
            "……",
            "嗯嗯嗯嗯。",
            "啊",
            "等",
            "我想问一",
            "我想问一。",
            "能不能帮我。",
            "小企鹅沿着冰面",
            "冰面找帽子！",
        ] {
            assert!(!sentence(text, spoken), "{text}");
        }
        for text in ["等一下！", "别说了", "先停一下。", "可以换一个吗？"] {
            assert!(sentence(text, spoken), "{text}");
        }
        assert!(!sentence("别说了", "他说别说了。"));
    }

    #[test]
    fn confirmation_only_for_current_hardware_playback() {
        let mut clip = playing();
        let bytes = packet(&[0; 32000]);
        for bad in [
            &bytes[..27],
            &bytes[..1024],
            &bytes[..32001],
            &packet(&[0; 38402]),
        ] {
            assert!(Probe::admit(bad, &mut clip, 1).is_none());
        }
        for at in [0, 4, 8, 12, 16, 20] {
            let mut old = bytes.clone();
            old[at] ^= 1;
            assert!(Probe::admit(&old, &mut clip, 1).is_none());
        }
        clip.hardware_started = false;
        assert!(Probe::admit(&bytes, &mut clip, 1).is_none());
        clip.hardware_started = true;
        let mut probe = Probe::admit(&bytes, &mut clip, 1).unwrap();
        assert!(Probe::admit(&bytes, &mut clip, 1).is_none());
        assert!(probe.result(None, 1).is_none());
        assert!(probe.result(Some(&clip), 2).is_none());
        assert!(probe
            .result(Some(&clip), 1)
            .unwrap()
            .contains("speech.confirmed"));
        clip.transport_failed = true;
        assert!(probe.result(Some(&clip), 1).is_none());
        clip.transport_failed = false;
        probe.received -= LIMIT;
        assert!(probe.result(Some(&clip), 1).is_none());
    }

    #[cfg(target_os = "macos")]
    pub(in crate::brain) fn say() -> Vec<u8> {
        let dir = std::env::temp_dir().join(format!("speech-check-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let wav = dir.join("input.wav");
        assert!(std::process::Command::new("/usr/bin/say")
            .args([
                "-v",
                "Tingting (Chinese (China mainland))",
                "-r",
                "190",
                "--file-format=WAVE",
                "--data-format=LEI16@16000",
                "-o"
            ])
            .arg(&wav)
            .arg("等一下。")
            .status()
            .unwrap()
            .success());
        let mut pcm = media::decode_output(&STANDARD.encode(std::fs::read(&wav).unwrap())).unwrap();
        std::fs::remove_file(wav).unwrap();
        std::fs::remove_dir(dir).unwrap();
        pcm.resize(32000, 0);
        pcm
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn local_vad_detects_a_spoken_interruption() {
        assert!(sustained_voice(&say()));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore = "requires installed local RMA Qwen ASR and explicit model acceptance"]
    async fn installed_chinese_interruption() {
        use crate::brain::worker::{ModelWorker, ModelWorkerConfig};
        let config: ModelWorkerConfig =
            serde_json::from_str(&std::env::var("ESPBOT_TEST_SPEECH_MODELS").unwrap()).unwrap();
        let worker = ModelWorker::new(config, std::env::temp_dir());
        assert!(worker
            .preload_asr_if_idle(worker.generation())
            .await
            .unwrap());
        let bytes = packet(&say());
        let mut clip = playing();
        let probe = Probe::admit(&bytes, &mut clip, 10).unwrap();
        let started = Instant::now();
        assert!(probe
            .check(&worker, bytes.clone(), "小企鹅找帽子。".into())
            .await
            .is_some());
        eprintln!(
            "Tingting local VAD and ASR confirmed in {:?}",
            started.elapsed()
        );
        let mut clip = playing();
        let probe = Probe::admit(&bytes, &mut clip, 10).unwrap();
        assert!(probe
            .check(&worker, bytes, "小呆说等一下。".into())
            .await
            .is_none());
    }
}
