# 小呆 responsiveness test framework: design

Status: proposal (Dec 2026)

Status: design only, no code changed. Read from `JasonGuoo/esp-bot` `main` at `24d1fe5` (cloned on the box). Nothing was built or run: the host runners need the Mac IDF checkout (`firmware/.toolchains`), which a fresh clone doesn't have. Claims about the uncommitted Mac tree come from the Copilot review; `automatic_followup` doesn't exist on `main`.

## 1. Where we are

The repo already has more test infrastructure than the pain suggests. The gap is that it sits at the wrong boundaries:

| Exists | Where | Limit |
|---|---|---|
| `bot_runtime` host tests, `tools/sim-bot shell` with virtual time (`tick N`) | `firmware/components/bot_runtime/tests/{simulator.c,test_runtime_near_face.c,run-host-macos.sh}` | Covers only `bot_runtime_step`. The audio gates (`bot_audio.c`, 1835 lines), the wire state machine (`brain_secure.c`, 1972 lines) and the board config in `app_main.c` have no host test, except `bot_audio_keyword`/`followup_vad` pieces. |
| Real firmware + real gateway over loopback TLS | `server/bot-server/src-tauri/src/brain/gateway/simulator_test.rs`, `server/bot-server/src-tauri/src/brain/gateway.rs` `mod tests` (36 tests, `presented_session*`) | The simulator is `#[cfg(target_os="macos")]`, spawns `tools/sim-bot`, and sits inside the Tauri crate (`use super::*`), so it needs the full Tauri build. Delays are real and per-test. The firmware side is the real runtime, but the device's "wire half" is a hand-written Rust fake. |
| Rolling p50/p95 latency vs budgets | `server/bot-server/src-tauri/src/brain/latency.rs` (`first_sound_ms` 700, `first_word_ms` 1500/2500), budgets in `docs/specs/responsive-assistant/acceptance.md` §2 | Production telemetry only. No test asserts it. |
| 17 TLA+ twins, 64 acceptance scenarios (`RA-ACC-*`), `tools/check-functional-regression.sh` (9 groups, includes `idf.py build`) | `formal/tla`, `tests/regression` | The full gate takes minutes and is a pre-merge gate, not an edit-loop. Acceptance rows are prose, not executable. |
| USB console `wake`/`stop`/`secure config`, `bot_debug` | `firmware/main/app_main.c:360-460` | No state events, no audio injection. |

So the proposal is mostly to extend these seams, not to start over.

## 2. Layers

```mermaid
flowchart TB
  subgraph FAST["Tier 0-1: seconds, no hardware, pre-commit"]
    CL["config lock<br/>(board config + Kconfig budgets)"]
    FR["FW-A: bot_runtime scenarios<br/>(simulator.c + virtual time)"]
    FA["FW-B: bot_audio rig<br/>(fake codec/AFE/MultiNet, real bot_audio.c)"]
    FP["FW-C: brain_proto<br/>(real wire state machine, no sockets)"]
    SS["SRV-A: fake-device simulator<br/>in-process, fake STT/LLM/TTS"]
    SB["SRV-B: latency budgets<br/>+ fault knobs"]
  end
  SC[("shared scenario files<br/>tests/contract/*.json<br/>+ recorded wire traces")]
  FR --- SC
  FP --- SC
  SS --- SC
  subgraph HIL["Tier 2: minutes, board attached, no human voice"]
    INJ["inject WAV at codec read<br/>(console: inject play wake_01)"]
    EVT["structured @ev serial events<br/>device-clock timestamps"]
    REAL["real bot-server + fake models"]
  end
  FAST -->|"pre-push"| HIL
  HIL --> AC["Tier 3: acoustic (Mac speaker, real models, human)<br/>existing ACC-xx, nightly or manual"]
  REPLAY["server.jsonl shape replay"] --> SB
```

### 2.1 Firmware

**FW-0 config lock (cheap, catches the silent-default class).** Move all behaviour-critical settings out of `app_main.c` into one pure function, `bot_board_config()` (runtime config, audio session options, followup, wake threshold, playback tail). `app_main` calls it. A host test asserts the whole struct against a golden `tests/contract/board_config.golden.json`; a change needs an explicit golden update in the same commit, which is visible in review. A script also checks Kconfig values (`BOT_AUDIO_PLAYBACK_TAIL_MS` default 800, `MULTINET_THRESHOLD_PERCENT` 80, window 3000) against `tests/contract/budgets.json`.

**FW-A runtime scenarios (feasible now).** Extend `simulator.c`, which already prints a snapshot per event with virtual time, with `expect` lines. Move to a JSON scenario, e.g.:
```json
{"name":"answer-then-listen","steps":[
 {"in":"link"},{"in":"audio-ready"},{"in":"wake"},{"in":"onset"},{"in":"end"},
 {"in":"thinking"},{"in":"reply 现在三点"},{"in":"playback-done"},
 {"expect":{"within_ms":300,"conversation":"waiting","followup_armed":true,"audio_session_requested":true}}]}
```
The existing runner already calls `arm_followup()` (bot_runtime.c:331) on REPLY_DONE/PLAYBACK_DONE, so most of this is adding `wake`, `playback-done` and `expect` commands. Port `run-host-macos.sh` to Linux too (`xcrun`, `__TEXT,__const` `.incbin`, `_binary_` prefix are Mach-O-only; the ELF variant is three lines). This lets cloud agents and Codex's sandbox run the tier, not just the Mac.

**FW-B bot_audio rig (the biggest missing piece).** Compile the real `bot_audio.c` + `bot_audio_keyword.c` + `bot_audio_start_buffer.c` on the host with fakes at four seams: `esp_codec_dev_read` (line 658, returns scripted 4-channel M/ref/M/N PCM), `esp_afe_sr_iface_t.feed/fetch` (scripted VAD state, wake result, `data_volume`), `esp_mn_iface_t` + `esp_mn_commands_*` (scripted detect, failures injectable), and `esp_timer_get_time` (virtual clock). `test_keyword_boundaries.c` already does the MultiNet fake pattern; this extends it. IDF's `linux` target is a poor fit (no ESP-SR, esp_codec_dev, BSP, websocket client), which is why the existing approach of clang + selected IDF headers + FreeRTOS POSIX headers is the right one; keep it. Needed refactor: none for compile; add a test-only `bot_audio_test_step(a, frames)` to run the capture loop deterministically instead of a FreeRTOS task, and expose the AFE-result handler (lines ~955-1090) through that.

**FW-C brain_proto (wire half of the firmware).** `brain_secure.c` mixes pure protocol logic (`text_message` 721-1050, `presentation_segment` 615-720, `secure_state_t` with `COMMITTED/WAIT_NEXT/PLAYING…`, index/seq/lease rules, 1659-1690 transitions) with `esp_websocket_client`, mbedtls, TCP sockets and a global `s` under a spinlock. Split into `brain_proto.c` (state + `brain_proto_on_text(state, json, now_us, &out)` returning bus commands/outgoing frames) and keep `brain_secure.c` as IO. This is the one real refactor; budget: ~1.5 days, flash-neutral (re-run `idf.py size` against the 34 KB headroom, `docs/specs/responsive-assistant/implementation-plan.md` §4.1). Until then, the server-side simulator must keep re-implementing the firmware's rules (see 2.2).

**FW-D HIL, no human voice and no per-test reflash.** One test image (`sdkconfig.hil`, app-only flash, then reused for all runs) adds:
1. `CONFIG_BOT_AUDIO_TEST_INJECT`: at the same `esp_codec_dev_read` seam, a source switch codec/PSRAM clip. Console commands: `inject load <name> <bytes>` (base64 chunks, once per session, 2 s clip ≈ 64 KB), `inject play <name>`, `inject silence <ms>`. Mono mic into M channels, ref channel zero (or recorded playback for echo tests).
2. `@ev` structured serial lines (see §5), timestamped with the device's `esp_timer`, so serial jitter doesn't enter the numbers.
3. `tools/hil.py` (pyserial) pairs the board to a test bot-server (`secure config` already exists), runs scenarios, parses `@ev`, asserts budgets: wake→listening, vad_end→first audio, playback done→relisten, wake-after-playback-ready.
Without a reflash: clips and scenarios stream over serial; thresholds can be changed via console `set` commands in the HIL image. Acoustic path (Mac speaker → mic, `afplay`; `tools/prepare_wake_test.py`, `docs/wake-test.md`) stays as Tier 3 because it's non-deterministic and tests the room, not the logic. QEMU has no ESP32-S31 target, so it's not an option.

### 2.2 Server

**SRV-A fake device in-process.** Replace the `sim-bot` subprocess dependence with a `FakeDevice` Rust module (test-only, next to `presented_session_with`) that speaks the real v3 frames over the loopback TLS gateway and also encodes the firmware's rules: it accepts `presentation.segment` only in COMMITTED inside a device-started turn, drops unsolicited segments, enforces index/seq/lease, shifts to WAIT_NEXT on the final segment, sends `audio.begin/commit` with `vad_end_ms`, playback receipts after `audio_ms + hold`, and honours Stop. Today every `gateway.rs` test hand-writes these rules inline; centralise them (and port from `brain_secure.c` 1659-1690, 680-690, 1012) with a rule-check against FW-C once that exists. Keep the real-firmware `sim-bot` rig (Mac-only) as an integration test.
Fake models: the repo already has the seams, `config.models.script` (a Python JSONL worker, see the `slow_tts.py` test), `config.harness.base_url` (HTTP LLM), and `brain_core.mode="http-only"`. Provide one `tests/fakes/fake_models.py` + HTTP stub with knobs `delay_ms`, `fail_after`, `empty_text`, `quiet_audio` taken from the scenario.

**SRV-B budgets and faults.** Use `tokio::time::pause()` where the pipeline is in-process, and measure server-added overhead (observed minus injected fake delay) so budgets are stable on any machine: ack ≤ 300 ms, first sound ≤ 700 ms, Stop→`session.cancelled` ≤ 100 ms (existing test `cancelling_a_reminder…` already asserts 500 ms), THINKING re-wake ≤ 300 ms. Fault matrix as scenario parameters: ASR `no_speech`/`audio_too_quiet`, all routes unavailable, slow LLM (2/10/30 s), TTS failure, disconnect mid-segment, duplicate commit. Assert the user-visible outcome, not just "didn't crash": a spoken/visible failure line and the device returning to listening within N ms.

**Replay.** `server.jsonl` is deliberately content-free (metadata, codes, stage durations, 3×1 MiB). It can't replay speech, but it can replay *shape*: a small converter turns a bad session into a scenario with the same stage durations and error codes (fake ASR returns after `asr_ms`, fails with the logged code…). Keep each such file as a regression fixture under `tests/contract/replay/`. For today's sessions this means the 19 conversations, 8 of them `no_speech`/`audio_too_quiet`, become fixtures.

### 2.3 Shared contract

One scenario format, two runners, plus a trace exchange so neither side can drift:

```json
{"name":"quiet-commit-retry","budget_ms":{"relisten":400},
 "timeline":[
  {"t":0,"dev":"wake"},
  {"t":120,"dev":"vad_start"},{"t":900,"dev":"vad_end"},
  {"t":905,"dev_out":{"method":"audio.commit","payload":{"frames":50}}},
  {"t":905,"fake_asr":{"error":"audio_too_quiet","after_ms":40}},
  {"expect_srv_out":{"event":"turn.failed","code":"asr_no_speech"},"within_ms":300},
  {"expect_dev":{"conversation":"listening","followup_armed":true},"within_ms":400}]}
```
- Firmware runner (FW-A/FW-C): plays `dev` events and server frames from the file; asserts `expect_dev` and the frames the device emits.
- Server runner (SRV-A): plays `dev_out` frames; asserts `expect_srv_out` and timings.
- Anti-drift: `tools/test-contract` runs the server runner first, which records the frames the real server actually emitted to `trace.jsonl`; the firmware runner then replays that recorded server output into `brain_proto` and the runtime. So the firmware is always tested against what the current server really sends, and the server against the frames the firmware spec says it sends (golden `dev_out`). The 64 `RA-ACC-*` rows become scenarios incrementally, starting with the ones that have timing budgets.

## 3. Gating without CI

AGENTS.md forbids GitHub CI and needs `[skip ci]`, so everything is local:

- `tools/test-fast` (shell, like `tools/sim-bot`): config lock → FW-A/B/C → SRV-A/B → contract. Target ≤ 60 s warm on the Mac (incremental cargo; to be measured, not yet known). `--only fw|srv|contract`. Exit codes follow `tools/check-functional-regression.sh` (0 pass, 1 fail, 2 incomplete) and it writes the same report layout under `~/Library/Caches/esp-bot/regression/`.
- Hooks via `git config core.hooksPath tools/githooks`: `pre-commit` runs the affected subset (path-based, ≤ 20 s), `pre-push` runs `test-fast`, `commit-msg` rejects a missing `[skip ci]`.
- `tools/test-hil` (≤ 5 min, board required, skips with exit 2 and an explicit `not_run` if none): flash HIL image only when firmware hash changed, then run `hil.py`. Run before flashing a release image and before telling the owner "fixed".
- Existing `tools/check-functional-regression.sh` stays as the pre-merge full gate; `test-fast` is its edit-loop subset. Tier 3 acoustic/real-model runs keep their `not_run` handling.
- Optional later: a launchd job on the Mac running `test-full` + HIL nightly and writing the report. A GitHub self-hosted runner would contradict the no-CI rule and needs an owner decision.
- Cloud agents can run Tier 0-1 once the Linux port exists, which also covers the Codex-in-the-tree problem: tests don't need to touch the working tree's flashing state.

## 4. Metrics and observability needed

- Device `@ev` lines (serial, and optionally one coalesced diagnostic frame later, since flash headroom is ~34 KB): `{"t":ms,"k":"state","from":"speaking","to":"waiting","why":"playback_done"}`, `{"k":"wake","r":"accepted|echo_tail|cooldown|not_ready|policy_unavailable|session_open","score":..}`, `{"k":"commit","frames":..,"dbfs":..,"voiced_ms":..}`, `{"k":"followup","armed":true,"window_ms":..}`, `{"k":"mn_policy","ok":false,"err":..,"retry":n}`. `bot_audio` already counts `suppressed_wakes`, `keyword_rejections`, `afe_feed_rejections`; the new part is the reason code and emission.
- Server: add `wake_to_listening`, `commit_to_ack`, `done_to_relisten` next to `first_sound_ms` in `server/bot-server/src-tauri/src/brain/latency.rs`, and an `idle_reason` log when a session ends right after an answer.
- Readiness preflight (`tools/preflight`): reports routes available, models loaded, board paired, wake status. Fails the HIL tier fast instead of producing misleading timing.

## 5. What would have caught today's bugs

| # | Bug | Test that catches it | Layer |
|---|---|---|---|
| 1 | `automatic_followup` default false, session ends after every answer | `answer-then-listen`: wake → answer → playback done, expect `followup_armed` + listening within 300 ms, using `bot_board_config()` (the golden diff also shows the changed default) | FW-0 + FW-A, seconds |
| 2 | Wake spent on near-silent committed turns the Mac rejects | FW-B: scripted VAD speech with −60 dBFS PCM must not produce a commit (or must be retried with the follow-up window open); contract scenario `quiet-commit-retry`: server returns `asr_no_speech`, device returns to listening without a new wake | FW-B + contract |
| 3 | Wake blocked 800 ms after playback | FW-B: playback end at t, scripted wake at t+300 must emit WAKE_DETECTED (budget `wake_ready_after_playback_ms` ≤ 300 in `budgets.json`, Kconfig default 800 fails the lock). HIL: `done→wake-accepted` latency | config lock + FW-B + HIL |
| 4 | MultiNet rebuild failure never retried | FW-B with `esp_mn_commands_update` failing once: expect `wake_status` back to READY within N ms (today `bot_audio.c` ~974-990 sets UNAVAILABLE, stamps `keyword_policy_epoch`, never retries) | FW-B |
| 5 | Model keys missing → `all_routes_unavailable` | SRV-B fault matrix: fake routes empty → spoken failure line within budget and device re-armed (`server/bot-server/src-tauri/src/brain/voice_lines.rs:39` has the line; test the end-to-end outcome). `tools/preflight` fails the HIL tier if the real App session has no keys | SRV-B + preflight |

## 6. Rollout

| Phase | Work | Effort | Win |
|---|---|---|---|
| 1 (~1 day, biggest win) | `tools/test-fast` + hooks; Linux-portable `run-host.sh`; `bot_board_config()` + golden lock + `budgets.json`; `expect`/`wake`/`playback-done` in `simulator.c`; 6 scenarios (answer-then-listen, quiet-commit-retry, stop, re-wake while thinking, post-playback wake, failure line) | 1 day | Bugs 1 and 3 and the shape of 2, with a seconds-long loop |
| 2 | FW-B `bot_audio` rig with fake codec/AFE/MN | 1.5-2 days | Bugs 2, 3, 4 |
| 3 | SRV-A `FakeDevice` + fake models + SRV-B budgets and fault matrix; preflight | 1.5-2 days | Bug 5, latency regression gate |
| 4 | Scenario format, trace exchange, `brain_proto` split | 2-3 days | No drift between firmware and server |
| 5 | HIL image: inject, `@ev`, `hil.py` | 2-3 days | No flash-and-ask loop; measured wake/commit/relisten latency |
| 6 | `server.jsonl` replay converter, Mac nightly job, acceptance rows → scenarios | ongoing | Field regressions become fixtures |

Risks: the `brain_proto` split touches the largest, least-tested firmware file, so do it only after FW-A/B are green, and re-check app size. Virtual-time budgets prove ordering and logic, not acoustics; Tier 3 remains the only evidence for wake accuracy and echo, as AGENTS.md already states. Don't touch the Mac tree while Codex is editing it; Phase 1 can be built and verified in a separate worktree.
