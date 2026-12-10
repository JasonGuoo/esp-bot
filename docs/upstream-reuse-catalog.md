# Reuse-first upstream catalog — 小呆 (updated 2026-11-16)

## 2026-11-25 responsive assistant design references

[Issue #36](https://github.com/JasonGuoo/esp-bot/issues/36) and the [responsive assistant specifications](specs/responsive-assistant/README.md) add the following reference decisions. This documentation change imports no upstream code or dependency; source versions, primary links and limitations are recorded in the [research note](specs/responsive-assistant/research.md).

| Reference | Reuse boundary | Decision |
| --- | --- | --- |
| AIRI voice Policy / Runtime | Pure event/state rules, revision checks, device-local interruption | Primary interaction-controller design reference; not a whole-framework migration or measured speed ranking |
| TEN extension groups | Message-driven execution and thread/process isolation | Apply isolation to existing Mac services; same-group callbacks still share a thread |
| Pipecat frame processor | Priority control/system frames and speech pipeline interruption | Add explicit queue bounds and asynchronous cancellation cleanup in our host |
| LiveKit Agents voice | Named speech interruption and completion evidence | Comparative reference; retain the selected OpenCode and local model stack |
| Sherpaw speaker tracking | Revisable speaker evidence and model-version-aware voiceprints | Data-model reference for late naming; keep current ECAPA and voice_album |

The RA target is not implemented by listing these references. Any future copied library/model code requires pinned license and dependency review as below.

> Decision: **stop reinventing existing hardware/software subsystems**. Default to a proven upstream driver, protocol, media engine, voice pipeline, or complete product mechanism before writing a new implementation. This is the permanent upstream research register: preserve links, what to borrow, integration boundaries and license caveats. **Listing is not a claim that the dependency has been integrated or tested on our board.**

Canonical system decision: [local-first-hybrid-brain.md](local-first-hybrid-brain.md). Hardware target: ESP32-S31-Korvo-1 **V1.1**, not S3; primary AI computer: user's **Mac M4 Pro / 48 GB unified memory** with Rust/Tauri **bot-server** as product entry point.

**Current design precedence:** [Household companion design](specs/household-companion/README.md)
defines the 2026-11-16 thin-device / Mac-backend architecture and the
[development plan](specs/household-companion/implementation-plan.md). Dated source-delivery
sections below are historical snapshots, not current acceptance claims. Earlier local-LLM
experiments do not replace the selected OpenCode harness, and upstream capability does not
prove it works in our current board image.

## 2026-11-16 memory selection

| Upstream | Reuse boundary | Decision and evidence |
| --- | --- | --- |
| [Graphiti v0.31.2](https://github.com/getzep/graphiti/releases/tag/v0.31.2) | Temporal entities/relations, episodes, household namespace, Saga summaries and retrieval; SQLite remains the source and job authority | HC-09 preferred candidate, not integrated. Apache-2.0 for this code version; databases/models retain separate licenses. Mac packaging, Chinese embeddings and actual model compatibility remain open implementation work. |
| [Letta Code](https://github.com/letta-ai/letta-code) | Background reflection input snapshots, source IDs, successful-commit watermarks and isolated memory edits | Reference, not a second agent runtime. Keep OpenCode; [MemFS](https://docs.letta.com/concepts/memfs) has no semantic index by default. Record any copied component's pinned license before implementation. |
| [Mem0 OSS](https://docs.mem0.ai/platform/platform-vs-oss) | Optional simpler fact retrieval if the graph candidate does not fit deployment needs | Alternative, not an added parallel dependency. Current OSS graph/temporal/Dream capabilities differ from platform and older tutorials. |

See the [dated source comparison](research/household-memory-open-source-2026-11-16.md)
and [family memory contract](specs/household-companion/household-memory.md).
Graphiti's default Saga summary is a short durable-knowledge brief, not a family diary or
learning-evidence report. Its reference MCP service is not our durable worker queue.
Self-hosted storage does not imply offline inference: model routes, source permissions,
Chinese language support and deletion propagation must be explicit in the adapter.

## 0. Discovery that changes implementation priority

**XiaoZhi has an actual ESP32-S31-Korvo-1 V1.1 board port.** Prioritize a line-by-line reuse/adaptation assessment of its S31 board-specific startup, ES8389 clocking, dual NS4150B speaker amplifiers, twin microphone acquisition, 800×480 RGB + GT1151, OV3660 camera orientation, Wi-Fi onboarding, Opus audio and wake workflow. **Do not substitute ESP32-S3 board pin maps.** The port specifically notes that ES8389 recovers its clock from BCLK (`use_mclk=false`), and cites GPIO7 for shared speaker PA enable.

- [XiaoZhi exact S31 Korvo-1 port documentation](https://github.com/78/xiaozhi-esp32/blob/main/main/boards/espressif/esp32-s31-korvo-1/README.md)
- [XiaoZhi S31 board directory](https://github.com/78/xiaozhi-esp32/tree/main/main/boards/espressif/esp32-s31-korvo-1)
- [XiaoZhi firmware](https://github.com/78/xiaozhi-esp32) — MIT license ([LICENSE](https://github.com/78/xiaozhi-esp32/blob/main/LICENSE)).
- [Espressif official S31 BSP](https://github.com/espressif/esp-bsp/blob/master/bsp/esp32_s31_korvo_1/README.md)
- [Espressif S31 V1.1 board user guide, including speaker connectors and assembly](https://docs.espressif.com/projects/esp-dev-kits/en/latest/esp32s31/esp32-s31-korvo-1/user_guide.html)

**Decision:** upstream port is the primary reference for device peripherals; preserve our unique Face UX, passive lifecycle, complete "小呆小呆" wake requirement, attention target arbitration, permissions and appearance designs.

## 1. Prioritized reuse matrix

| Upstream | Proven functionality / why it matters | Proposed reuse | Decision / license caution |
| --- | --- | --- | --- |
| [78/xiaozhi-esp32](https://github.com/78/xiaozhi-esp32) | ESP32 voice robot; Opus/WS or MQTT+UDP, MCP commands; **exact S31 Korvo board adaptation** | Reuse/audit board audio/display/camera/network drivers, stream lifecycle and tool patterns; keep custom UI/runtime | **P0** source/adaptation candidate. MIT source license; any included third-party components/assets have separate terms. Do not wholesale fork whole product. |
| [xinnan-tech/xiaozhi-esp32-server](https://github.com/xinnan-tech/xiaozhi-esp32-server) | Self-hosted XiaoZhi backend; WS, MQTT+UDP, LLM, knowledge/MCP | Learn how the protocol routes media and tools; borrow reusable pieces where sensible | **P1** interoperability/reference, **not** replacement for Rust/Tauri bot-server. MIT ([license](https://github.com/xinnan-tech/xiaozhi-esp32-server/blob/main/LICENSE)). |
| [huggingface/speech-to-speech](https://github.com/huggingface/speech-to-speech) | VAD→STT→LLM→TTS and real-time WS; MLX LLM + MLX audio paths on Apple Silicon; local/cloud backend adapters | Historical initial speech-service candidate; compare reusable adapters without replacing the currently integrated OpenCode and local workers | Reference. Apache-2.0 code license ([LICENSE](https://github.com/huggingface/speech-to-speech/blob/main/LICENSE)); each model/voice/weights has its own license. |
| [Hugging Face Reachy Mini local conversation](https://huggingface.co/blog/local-reachy-mini-conversation) | Runs voice intelligence on nearby laptop; realtime-compatible socket independent of robot client | Copy **architectural pattern**: robot thin client, local MLX brain, switchable provider | **P0** reference. [Reachy Mini SDK](https://github.com/pollen-robotics/reachy_mini) Apache-2.0; **its hardware design assets are CC BY-SA-NC** — not suitable to casually copy for a commercial physical shell. |
| [Home Assistant Assist + Wyoming](https://www.home-assistant.io/integrations/wyoming) / [OHF-Voice/wyoming](https://github.com/OHF-Voice/wyoming) | Local modular speech-to-phrase, Whisper, Piper, wake and binary-audio events | Optional **adapter** for local ASR/TTS processes; inspect event+binary framing, health/service discovery | **P1** adapter/reference. Wyoming on trusted LAN has no built-in auth/encryption; do not expose untrusted. Validate exact versions and licenses. |
| [OpenVoiceOS message bus](https://github.com/OpenVoiceOS/ovos-messagebus) | WS publish/subscribe skill components and service separation | Message-envelope design and command/topic naming patterns | **P2** architecture reference; do not add an extra device broker or duplicate bot_bus. Apache-2.0 for messagebus. |
| [Espressif esp-bsp S31](https://github.com/espressif/esp-bsp/blob/master/bsp/esp32_s31_korvo_1/README.md) | Board LCD, GT1151, ES8389, camera and speaker reference drivers | **Primary official board abstraction** | **P0**, compatible with S31 IDF target. Pin/resource ownership must stay in bot_platform/audio owner. |
| [Espressif ESP-SR](https://github.com/espressif/esp-sr) | S31 WakeNet/AFE/MultiNet, VAD, echo cancellation | **P0** on-device wake "小呆小呆" (requires a real trained/provisioned four-syllable model), optional simple offline commands | Firmware library/models have separate redistribution/weight/licensing requirements; NEVER claim the wake model already exists. |
| [Espressif esp-gmf](https://github.com/espressif/esp-gmf) / [gmf examples](https://github.com/espressif/esp-gmf/blob/main/gmf_examples/README.md) | Audio record/playback, AEC, simple player, JPEG/MJPEG, video renderer, BT audio examples | **P0** prefer standard audio/AV pipeline to new custom player; evaluate supported S31 combinations | Verify example board/target compatibility and component versions before copying. |
| [Espressif esp_codec_dev](https://github.com/espressif/esp-audio-dev/blob/main/esp_codec_dev/README.md) | Standard codec ownership; ES8389 playback/capture | Use alongside BSP/GMF; avoid writing another ES8389 driver | **P0**. Version 1.x→2.x interface changed; pin exact compatible versions. |
| [han0519/esp32-s31-vocat](https://github.com/han0519/esp32-s31-vocat) | S31 pet: round LVGL face, camera/MJPEG, local wake, SD/online media, cloud chat | S31-specific implementation samples for image/media scenes, firmware UX and audio concurrency | **P1** reference: *different board* and sensor/pin layout. Application source Apache-2.0 per README; dependencies have upstream licenses. |
| [M5Stack StackChan](https://github.com/m5stack/StackChan) / [product](https://docs.m5stack.com/en/StackChan) | Compact cute desktop bot with camera, dual servos, mic/speaker and stand | **Mechanical/UX reference** for attractive pan/tilt body and accessible speaker acoustics | **P1** hardware reference, **not** mechanically compatible with Korvo display. Review CAD/license before reuse. |
| [Pollen Reachy Mini](https://github.com/pollen-robotics/reachy_mini) | Mature miniature robot with motion SDK and a local daemon | Head-movement mechanics, calibration and device/daemon separation | **P1** reference. Hardware CC BY-SA-NC; don't incorporate shell files for a commercial product without appropriate rights. |

## 2. Mac M4 Pro 48 GB software selection

**Selected product host: Rust + Tauri bot-server**. It owns discovery, pairing, device/session registry, permissioned tools, service health, local-first provider routing, media control, Mac UI and logs. A proven Python or other process may provide STT/LLM/TTS behind loopback HTTP/WS; **Rust does not need to reimplement inference engines or model decoders**.

**Historical October 30 experiment list, not the current model selection:** the selected
OpenCode and local adapters are recorded in section 6; the following remains comparison material.

- Speech pipeline: HF Speech-to-Speech, preferably MLX on Apple Silicon; compare warm-idle latency and real streaming/barge-in. See [Mac/local instructions](https://github.com/huggingface/speech-to-speech).
- STT: project's supported Parakeet/Whisper-MLX/Qwen3-ASR adapters, or independently hosted Wyoming Whisper; test actual Chinese wake-free dialogue and languages on M4 Pro.
- LLM: an MLX quantized 4B–9B instruct model as *initial candidate*; upgrade only when quality/latency justify it. 48 GB does not imply unlimited simultaneous model residence; measure complete system memory.
- TTS: Qwen3-TTS via the project's MLX audio backend and simpler Piper/Kokoro alternatives; benchmark first-byte speech, Mandarin intelligibility and multi-stream echo.
- Internet search/tools: **on Bot Server only by default**, with explicit opt-in; local ASR/LLM/TTS do **not** mean the Mac itself must be disconnected from the internet. Search tool content is untrusted.
- Optional visual intelligence: local MLX-VLM server behind capability adapter; defer until actual need and memory budget known.

**Engineering policy:** warm model pool for frequently used local providers, streaming text→speech output, cancellation/barge-in propagation, latency histograms and cloud-invocation counters. No invented latency or no-cost claims: compute electricity, external search APIs and licensing still cost resources.

## 3. What not to reinvent / what we do keep

**Reuse** board BSP and XiaoZhi S31 adaptations, ESP-SR, audio codecs/GMF, existing realtime speech process, std Apple MLX tooling, standardized BLE provisioning, off-the-shelf servos/brackets, and officially released enclosure CAD whenever compatible.

**Own** the product experience (passive "小呆" behavior), attention/gaze selection, Face theme UI, a narrow transport adapter, local-first service policy, pairing/permissions, Tauri console and hardware-safe motor adapter. ESP runtime still owns wake and physical control; LLM never sends 20–50 Hz raw servo or gaze commands.

**Do NOT** fork and maintain an entire new audio codec, Bluetooth implementation, ASR/TTS framework, motor control stack, custom general-purpose event broker, or incompatible 3D model if an upstream implementation covers it.

### Provenance, legal and change-control checklist

1. Prefer an **adapter wrapping an upstream library** to copy/paste. Record upstream URL, revision/tag, dependent models and codec/patent constraints.
2. Verify **all** software/assets/weights licenses separately (SDK license != model weights != hardware CAD license).
3. Keep source NOTICE / attribution required by each license.
4. Test board **revision**, pin allocation and codec sample rates before importing a driver.
5. Document which features are **implemented, planned, validated on real hardware**, not just advertised.
6. Treat this catalog as a maintained decision record; review upstream versions before each adoption, without replacing canonical architecture.

## 4. Further verified hardware and Bluetooth references (2026-10-30)

See [off-the-shelf-hardware.md](off-the-shelf-hardware.md) for vendor specs, assembly/weight/connector cautions and practical purchasing shortlist.

- [Official Espressif Korvo-1 V1.1 3D case STL/STEP](https://github.com/espressif/esp-dev-kits/tree/master/examples/esp32-s31-korvo/3d-printed-case): **top/bottom/stand/light-guide** models for exact board; verify commercial CAD rights before deriving shell designs.
- [Hiwonder 2 DoF metal pan tilt with 2 LD-1501MG servos](https://www.hiwonder.com/collections/all-product/products/pan-tilt): preferred sturdier candidate; fit, servo power, moving-head load NOT validated.
- [DFRobot FIT0004 standard-servo tilt/pan bracket](https://www.dfrobot.com/product-340.html): economical metal alternative, **servos not included**.
- [Little Bird passive stereo speaker pair 2 × 45mm 4Ω/3W PH2.0](https://littlebirdelectronics.com.au/products/2-x-45mm-4ohm-4-3w-stereo-speaker-with-ph2-0-plug): may suit on-board two 3W PAs **after connector polarity/housing verification**.
- [cgro00/desk-robot](https://github.com/cgro00/desk-robot): real moving robot with screen, speaker and PC-side Brain; alternate board (XIAO S3), not a drop-in enclosure.
- [han0519/esp32-xiaofeng](https://github.com/han0519/esp32-xiaofeng): S31 Bluetooth **A2DP Sink**/AVRCP/HFP example and ESP-GMF media UI, potentially useful for Mac-to-Bot speaker playback over BT. **Its declared audio codec and PSRAM differ from official ES8389/16MB Korvo V1.1; inspect real board init before attempting reuse.** BT speaker receive does not solve Bot microphone or secure control fallback.
- [stack-chan/stack-chan](https://github.com/stack-chan/stack-chan): existing open case, mechanics and motion design; 2.0-inch StackChan chassis is not sized for 4.3-inch Korvo.

## 5. Device runtime adapters delivered in source (2026-11-06)

The local runtime now uses the official S31 BSP 1.1.0, esp_codec_dev 1.5 series,
ESP-SR 2.6.1, esp_video 2.4.1, human_face_detect 0.5.2 and esp-dl 3.3.14.
The exact source paths, inspected commits and adaptation boundaries are recorded
in [local-runtime.md](local-runtime.md), [bot_audio README](../firmware/components/bot_audio/README.md)
and [bot_vision README](../firmware/components/bot_vision/README.md).

Drivers and inference come from those components. Project code supplies bounded
ownership, local behavior, permission/token gates, cancellation, snapshot conversion,
quality handling and the existing Face presentation. No whole XiaoZhi fork or alternate
board pin map was imported. GMF remains an option for a later richer media pipeline;
it is not claimed to be part of this source integration.

Hardware is awaiting delivery. No compilation, dependency resolution, tests, flash,
CI or device execution occurred for this delivery. The complete 小呆小呆 acoustic
model is still absent. Official face detection is not family identity or human-gaze
recognition; audio AEC/DOA and secure Mac media remain subsequent integrations.

## 6. Mac adapters delivered in source (2026-11-06)

The user's choice replaces the earlier exploratory local-LLM selection
with **OpenCode v2**. The active default order, updated **2026-11-13**, is
**GLM Coding Plan → DeepSeek Flash**; Qwen remains an optional disabled route.
ASR, TTS, enrolled face/speaker embeddings and the personal memory store remain
local. See [mac-bot-server.md](mac-bot-server.md) for the current composition.

| Upstream reused | Source integration | Exact provenance / boundary |
| --- | --- | --- |
| [OpenCode v2.2.5](https://github.com/anomalyco/opencode/releases/tag/v2.2.5) | Official CLI server and native v2 HTTP/SSE, sessions, permissions and MCP | [mac-opencode.md](mac-opencode.md); no replacement agent loop or invented balance API |
| [Apple MLX Whisper example](https://github.com/ml-explore/mlx-examples/tree/main/whisper) / `mlx-whisper` 0.4.3 | Local Mandarin-capable ASR adapter | Official inference engine; multilingual converted Whisper weights are a separately pinned model artifact |
| [SpeechBrain](https://github.com/speechbrain/speechbrain) 1.1.2 / official ECAPA model | Local speaker embeddings | Enrollment and conservative matching are product code; no voice cloning or authentication claim |
| [OpenCV Zoo](https://github.com/opencv/opencv_zoo) YuNet/SFace / OpenCV 4.13.0.92 | Official detector, alignment and face embeddings | Fixed model revisions/checksums; model licenses recorded separately from the OpenCV package |
| macOS `/usr/bin/say` | Explicitly installed Mandarin system voice, WAV conversion and child-process cleanup | Does not download or clone a voice; no streaming first-audio claim |
| [Playwright MCP](https://github.com/microsoft/playwright-mcp/releases/tag/v0.0.84) | Optional official isolated browser server | Existing `browser` MCP config is inherited; a pinned example is supplied, not installed during delivery |
| [MCP Python SDK](https://github.com/modelcontextprotocol/python-sdk/releases/tag/v2.3.0) + [DeepSeek Search/Fetch](https://api-docs.deepseek.com/guides/search/) | Small optional `deepseek-search` adapter using the official SDK and real provider endpoints | No synthetic search results or copied protocol implementation; paid calls need the user's own eligible credentials |

Engine/model revisions, licenses, download receipts and explicit provisioning are
recorded in [mac-local-models.md](mac-local-models.md) and
[local-models/NOTICE.md](../server/bot-server/local-models/NOTICE.md). SQLite memory,
permission boundaries, child-friendly scene constraints, cancellation and the
versioned device gateway are application adapters around these upstream systems.

No tests, builds, model/API calls, dependency installation or CI were run for this
source delivery. Rust/Python dependency resolution and actual Mac/device behavior
remain unverified. The firmware WSS v3 client is still separate pending work.

## 2026-12-05 收音/播放源码对照

官方 esp-skainet 固定 `97885d425d951b41a50747e2c33743d0e233a3e3`；XiaoZhi 固定 `64fce182127080bcb7854c13206dc37a60ccd217`。对照 VAD cache、静音状态、feed/fetch、播放排空事件、在途输出与AEC模式边界，具体源链接、采用范围和未运行的实板对照见 [静默收音失败记录](review-silent-input-2026-12-05.md)。本轮没有复制上游实现或新增依赖。
