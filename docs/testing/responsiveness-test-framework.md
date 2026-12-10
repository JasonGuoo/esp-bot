# 小呆 responsiveness test framework: design

Status: Phase 1 implemented (Dec 2026); later phases remain proposal

**Phase 1 status.** Landed: Kconfig/`sdkconfig.defaults` config lock with golden file and `budgets.json`; wake-eligibility and policy-retry helpers registered in `firmware_host.py`; simulator `wake`, `playback-done` and `expect` plus three scenarios (`answer-then-listen`, `stop`, `re-wake while thinking`); `tools/preflight`; `tools/test-fast` (default `suite,firmware,config-lock`; `--push` adds `server` and an advisory preflight) with `tools/install-hooks` and `tools/githooks` (`pre-commit`, `pre-push`, advisory `commit-msg`). `run.py --subset-ok` lets a fully passing subset exit 0. Known gaps: the policy retry has no bounded backoff (the current rule is encoded as is); Phase 1b (Linux port) is not done; a simulator `wake` never exercises `bot_audio` tail, debounce or the AFE fence.

Original design notes (pre-implementation): design only, no code changed. Written against `24d1fe5`. This checkout of `main` is clean, so a reported Mac working tree of about 39 uncommitted paths (`bot_audio.c`, `bot_runtime.c`, `app_main.c`, `simulator.c`, `simulator_test.rs` and more) was not rechecked here. `automatic_followup` and `require_onset_energy` are absent on this `main`; line numbers and defaults on a dirty Mac tree may differ. Re-verify every file:line before implementing. Nothing was built or run: the host runners need the Mac IDF checkout (`firmware/.toolchains`), which a fresh clone doesn't have.

## 1. Where we are

The repo already has more test infrastructure than the pain suggests. The gap is that it sits at the wrong boundaries:

| Exists | Where | Limit |
|---|---|---|
| 17 ASan/UBSan C host tests, plus `tools/sim-bot shell` with virtual time (`tick N`) | `tests/regression/firmware_host.py` (15 programs, then `firmware/components/bot_runtime/tests/run-host-macos.sh` for `test_runtime_near_face` and `test_proactive`); simulator is `firmware/components/bot_runtime/tests/simulator.c` | Not only `bot_runtime_step`. The 17 cover attention, face, vision, `followup_vad`, keyword boundaries, and two runtime programs. They do not compile `bot_audio.c` or `brain_secure.c`. Both runners need `firmware/.toolchains/esp-idf` and a generated `firmware/build/config/sdkconfig.h` (`run.py` treats those as firmware prerequisites; `run-host-macos.sh` exits if `sdkconfig.h` is missing). |
| Real firmware + real gateway over loopback TLS | `server/bot-server/src-tauri/src/brain/gateway/simulator_test.rs`, `server/bot-server/src-tauri/src/brain/gateway.rs` `mod tests` (36 tests, `presented_session*`) | The simulator is `#[cfg(target_os="macos")]`, spawns `tools/sim-bot`, and sits inside the Tauri crate (`use super::*`), so it needs the full Tauri build. Delays are real and per-test. The firmware side is the real runtime, but the device's "wire half" is a hand-written Rust fake. |
| Rolling p50/p95 latency vs budgets | `server/bot-server/src-tauri/src/brain/latency.rs` (`first_sound_ms` 700, `first_word_ms` 1500/2500). The same budgets are in `docs/specs/responsive-assistant/acceptance.md` §2; the file's own comment points at `docs/review-ux-2026-11-18.md` §2 | `percentiles_and_budgets_over_a_rolling_window` unit-tests the rolling arithmetic. Nothing asserts the live pipeline. |
| 17 TLA+ twins, 64 acceptance scenarios (`RA-ACC-*`), `tools/check-functional-regression.sh` | `formal/tla`, `tests/regression` | The shell is a wrapper over `tests/regression/run.py`. Nine groups; the firmware build group is `./firmware/idf.sh build` (`idf.sh` execs `idf.py`). The full gate takes minutes and is a pre-merge gate, not an edit-loop. Acceptance rows are prose, not executable. |
| USB console `wake`/`stop`/`secure config`, `bot_debug` | `firmware/main/app_main.c:360-460` | No state events, no audio injection. |
| Production defaults | `bot_runtime_default_config()` (`bot_runtime.c`) and the Kconfig-backed `bot_audio_default_config()` (`bot_audio.c`). `app_main` then overrides uplink, barge-in, and output volume | Behaviour-critical settings are not only in `app_main.c`. `firmware/sdkconfig.defaults` pins MultiNet threshold 80 and window 3000. It does not pin `BOT_AUDIO_PLAYBACK_TAIL_MS` (Kconfig default 800), `BOT_AUDIO_WAKE_DEBOUNCE_MS` (Kconfig default 2000), or `BOT_RUNTIME_WAKE_DEBOUNCE_MS` (Kconfig default 1500). `firmware/sdkconfig` is gitignored. |

`arm_followup()` is defined at `bot_runtime.c:331`. The `PLAYBACK_DONE` call sites are later (`bot_runtime.c:1120` and `:1128`); the `REPLY_DONE` case starts at `:1390` and calls it at `:1429`, `:1439`, and `:1441`. The simulator snapshot field is `followup` (the value of `followup_armed`). There is no `wake` or `playback-done` command on `main`. The printed snapshot also has no `audio_session_requested`.

`esp_codec_dev_read` (`bot_audio.c:658`) returns 4-channel M/ref/M/N PCM only when `reference_input` is on (`codec_channels` is 4 or 2 at `bot_audio.c:394`). The hardware-reference AEC Kconfig defaults off, so the default capture is 2 channels. `test_keyword_boundaries.c` fakes `esp_mn_iface_t.detect/clean/get_results` only. It does not cover `esp_mn_commands_*` or `bot_audio_keyword_set_policy`. A failed `set_policy` is not retried on every PCM frame (`bot_audio.c:972-990` stamps the epoch and mode). It does run again on a gate-epoch or command-mode change, and `recover_afe()` clears `keyword_policy_epoch` (`bot_audio.c:324`) so the next fetch retries. `slow_tts.py` is written inline inside a gateway test, not checked in as a file.

The ~34 KB app headroom is `docs/specs/responsive-assistant/implementation-plan.md` §4.1. AGENTS.md forbids GitHub CI. It never mentions `[skip ci]`; recent commits use that trailer anyway. `cancelling_a_reminder_during_tts_fences_the_actual_gateway` asserts under 500 ms until `session.cancelled` while cancelling a reminder during TTS. That is not a device-Stop budget.

So the proposal is mostly to extend these seams, not to start over.

## 2. Layers

```mermaid
flowchart TB
  subgraph PRE["Tier 0: pre-commit, no hardware"]
    CL["config lock<br/>Kconfig + sdkconfig.defaults<br/>+ two config helpers"]
    FR["FW-A line scenarios<br/>expect / playback-done / wake<br/>plus wake and retry helpers"]
  end
  subgraph PUSH["Tier 1: pre-push, minutes, no hardware"]
    FAST["tools/test-fast<br/>wrapper over run.py --only"]
  end
  P1B["Phase 1b: Linux port of<br/>run-host-macos.sh and firmware_host.py<br/>needs IDF 6.1 + idf.sh reconfigure"]
  subgraph LATER["Phase 2-4, still no board"]
    FA["FW-B full bot_audio rig<br/>including bot_audio_afe.c"]
    FP["FW-C brain_proto split<br/>after characterization tests"]
    SS["SRV-A FakeDevice<br/>inside the Tauri test module"]
    SB["SRV-B budgets and faults<br/>clock abstraction, not pause alone"]
  end
  SC[("Phase 4 JSON scenarios<br/>tests/contract/*.json<br/>schema_version 1, virtual ms")]
  FP --- SC
  SS --- SC
  subgraph HIL["Tier 2: minutes, board, no human voice"]
    INJ["inject at codec read<br/>own sdkconfig, I2S pacing kept"]
    EVT["@ev behind CONFIG_BOT_AUDIO_TEST_EVENTS<br/>off in production"]
    REAL["real bot-server + fake models"]
  end
  PRE --> PUSH
  PUSH --> LATER
  LATER --> HIL
  HIL --> AC["Tier 3: acoustic<br/>Mac speaker, real models, human<br/>echo and barge-in when the reference channel is zero"]
  REPLAY["server.jsonl shape replay"] --> SB
  P1B -.-> PRE
```

### 2.1 Firmware

**FW-0 config lock.** Two helpers, not one function that swallows `app_main`:

- `bot_board_config()` returns the production runtime and audio configs, including the post-default overrides in `app_main` (`allow_audio_uplink = true`, `allow_barge_in` from `CONFIG_BOT_AUDIO_AEC_BARGE_IN`, output volume from the loaded voice settings). A host test asserts that struct against `tests/contract/board_config.golden.json` with no environment override. A golden change is an explicit diff in the same commit.
- `bot_audio_session_options_from_state()` covers the session-options block at `app_main.c:563-585`: `deliver_pcm`, `retain_start`, `waiting_for_followup`, `local_commands`, `allow_wait_supplement`, `stop_only`, and the speaker-only proactive lease. `require_onset_energy` is not a field on this `main`. Onset energy is the `followup_vad.h` predicate `bot_audio_speech_frame`. If a dirty Mac tree adds the field, include it only after re-reading that tree.

Lock both Kconfig defaults and the tracked `firmware/sdkconfig.defaults` against `tests/contract/budgets.json`. Do not read the gitignored `firmware/sdkconfig`. When `firmware/build/config/sdkconfig.h` is present, cross-check it too. The effective wake-ready delay after playback is not the 800 ms tail alone. It also includes the DMA/AFE fence, the AFE reset, and `BOT_AUDIO_WAKE_DEBOUNCE_MS` (Kconfig default 2000, not pinned in `sdkconfig.defaults`). `BOT_RUNTIME_WAKE_DEBOUNCE_MS` (Kconfig default 1500, also unpinned) is a separate runtime gate. A `budgets.json` pin of only the tail does not describe when a wake can be accepted.

**FW-A runtime scenarios.** Phase 1 stays on the existing line-oriented simulator. JSON scenarios wait for Phase 4. Add:

- `playback-done <id>`
- `expect key=value … within <ms>`, using snapshot fields that exist today (`followup`, not `followup_armed`)
- `wake`, which is still missing on `main`

`arm_followup()` already runs on `REPLY_DONE` / `PLAYBACK_DONE` at the call sites above. Phase 1 scenarios that use this runner are `answer-then-listen`, `stop`, and `re-wake while thinking`, registered in `tests/regression/scenarios.json`. `answer-then-listen` catches a follow-up default only if the runner uses the production `bot_board_config()` path and no environment override. A post-playback `wake` in `simulator.c` never sees `bot_audio`'s tail, debounce, or AFE fence.

Porting the host runners to Linux is Phase 1b, not Phase 1. Port both `run-host-macos.sh` and `firmware_host.py` (`xcrun`, `__TEXT,__const` `.incbin`, and the `_binary_` prefix are Mach-O-only; `firmware_host.py` repeats that pattern). Cloud agents also need the IDF 6.1 checkout and `./firmware/idf.sh reconfigure` so `firmware/build/config/sdkconfig.h` exists. That is not a three-line ELF tweak, and it is not enough for a cloud agent to run Tier 0 on a fresh clone.

**FW-B bot_audio rig.** Do not start by compiling `bot_audio.c` unchanged. It `#error`s unless `CONFIG_IDF_TARGET_ESP32S31` is set (and unless the ES8389 codec driver and `MODEL_IN_FLASH` are selected). It pulls in the BSP, I2S, the codec, DOA, and a FreeRTOS capture loop around a private struct. `bot_audio_afe.c` is part of that rig.

First, extract pure helpers in the style of `followup_vad.h` and register them in `firmware_host.py`:

- `bot_audio_wake_eligible()` — playback tail, DMA/AFE fence, AFE reset, and `BOT_AUDIO_WAKE_DEBOUNCE_MS`
- `bot_audio_policy_retry_due()` — bounded backoff, never per frame; due on epoch or mode change and after AFE recovery

The full rig (fake `esp_codec_dev_read`, `esp_afe_sr_iface_t.feed/fetch`, `esp_mn_iface_t` plus `esp_mn_commands_*` / `set_policy`, and `esp_timer_get_time`) is a later phase, about 4–6 days as a planning estimate, not a measurement. Script 2-channel PCM by default. Use 4-channel M/ref/M/N only for the reference-on path. IDF's `linux` target stays a poor fit (no ESP-SR, esp_codec_dev, BSP, websocket client); keep clang plus selected IDF headers plus FreeRTOS POSIX headers for the pieces that can be extracted. A test-only `bot_audio_test_step` is part of the full rig, not a prerequisite for the helpers.

**FW-C brain_proto (wire half of the firmware).** `brain_secure.c` mixes pure protocol logic (`text_message`, `presentation_segment`, `secure_state_t` with `COMMITTED` / `WAIT_NEXT` / `PLAYING`, index/seq/lease rules) with `esp_websocket_client`, mbedtls, TCP sockets, and a global `s` under a spinlock. Split into `brain_proto.c` (state + `brain_proto_on_text(state, json, now_us, &out)` returning bus commands and outgoing frames) and keep `brain_secure.c` as IO. Write characterization tests against the current file before splitting. Planning estimate about 5–7 days, which is Phase 4, not 1.5 days. Re-run `./firmware/idf.sh size` against the ~34 KB headroom in `docs/specs/responsive-assistant/implementation-plan.md` §4.1 (`idf.sh` forwards to `idf.py`). Until the split is green, the server-side simulator keeps re-implementing the firmware's rules (see 2.2).

**FW-D HIL, no human voice and no per-test reflash.** One test image uses its own sdkconfig (do not edit the gitignored `firmware/sdkconfig`), app-only flash, then reused for all runs:

1. `CONFIG_BOT_AUDIO_TEST_INJECT`, off in production images: at the `esp_codec_dev_read` seam, a source switch between the codec and a PSRAM clip. Keep I2S pacing. Do not drain the clip in a tight loop and call the result a latency. Console commands: `inject load <name> <bytes>` (base64 chunks, once per session), `inject play <name>`, `inject silence <ms>`. Default clips are 2-channel. A zero reference channel does not test echo or barge-in; those stay Tier 3.
2. `@ev` lines only when `CONFIG_BOT_AUDIO_TEST_EVENTS` is on (see §4), timestamped with the device's `esp_timer`.
3. `tools/hil.py` (pyserial) pairs the board to a test bot-server (`secure config` already exists), runs scenarios, parses `@ev`, and asserts budgets: wake→listening, vad_end→first audio, playback done→relisten, wake-after-playback-ready.

Without a reflash: clips and scenarios stream over serial; thresholds can be changed via console `set` commands in the HIL image. Acoustic path (Mac speaker → mic, `afplay`; `tools/prepare_wake_test.py`, `docs/wake-test.md`) stays Tier 3 because it is non-deterministic and tests the room, not the logic. QEMU has no ESP32-S31 target, so it is not an option.

### 2.2 Server

**SRV-A fake device in-process.** Replace the `sim-bot` subprocess dependence for the fast tier with a `FakeDevice` that stays inside the Tauri test module, next to `presented_session_with`. It speaks the real v3 frames over the loopback TLS gateway and encodes the firmware's rules: it accepts `presentation.segment` only in `COMMITTED` inside a device-started turn, drops unsolicited segments, enforces index/seq/lease, shifts to `WAIT_NEXT` on the final segment, sends `audio.begin` / `audio.commit` with `vad_end_ms`, playback receipts after `audio_ms + hold`, and honours Stop. Today every `gateway.rs` test hand-writes these rules inline; centralise them, and check them against FW-C once that exists. Keep the real-firmware `sim-bot` rig (Mac-only) as an integration test.

Fake models: the repo already has the seams, `config.models.script` (a Python JSONL worker; `slow_tts.py` is created inline in that test), `config.harness.base_url` (HTTP LLM), and `brain_core.mode="http-only"`. Provide one `tests/fakes/fake_models.py` plus an HTTP stub with knobs `delay_ms`, `fail_after`, `empty_text`, `quiet_audio` taken from the scenario.

`tokio::time::pause()` is not available as the crate is built. `Cargo.toml` enables `macros`, `net`, `time`, `sync`, `process`, `io-util`, `fs`, and `rt-multi-thread`, not `test-util`. The pipeline also stores `std::time::Instant` (`fast_core.rs`, `flow.rs`, `media.rs`, and the dialogue tests), which `pause()` does not freeze. A virtual clock needs the `test-util` feature and a clock abstraction around those instants. Do not treat a paused-tokio test as a latency proof until that exists.

**SRV-B budgets and faults.** Measure server-added overhead (observed minus injected fake delay) on that clock, so budgets are stable on any machine: ack ≤ 300 ms, first sound ≤ 700 ms, Stop→`session.cancelled` ≤ 100 ms, THINKING re-wake ≤ 300 ms. The existing `cancelling_a_reminder_during_tts_fences_the_actual_gateway` test asserts 500 ms for cancelling a reminder during TTS. It is not the device-Stop budget; do not cite it as one. Fault matrix as scenario parameters: ASR `no_speech` / `audio_too_quiet`, all routes unavailable, slow LLM (2/10/30 s), TTS failure, disconnect mid-segment, duplicate commit. Assert the user-visible outcome: a spoken or visible failure line and the device returning to listening within N ms. One quiet commit retries. Two empty inputs in a row end the device session; see §2.3.

**Replay.** `server.jsonl` is deliberately content-free (metadata, codes, stage durations, 3×1 MiB). It can't replay speech, but it can replay *shape*: a small converter turns a bad session into a scenario with the same stage durations and error codes (fake ASR returns after `asr_ms`, fails with the logged code). Keep each such file as a regression fixture under `tests/contract/replay/`. For today's sessions this means the 19 conversations, 8 of them `no_speech` / `audio_too_quiet`, become fixtures.

### 2.3 Shared contract

Phase 4. One scenario format, two runners, plus a trace exchange so neither side can drift. `t` is virtual device milliseconds. `schema_version` is 1.

```json
{"schema_version":1,"name":"quiet-commit-retry","budget_ms":{"relisten":400},
 "timeline":[
  {"t":0,"dev":"wake"},
  {"t":120,"dev":"vad_start"},{"t":900,"dev":"vad_end"},
  {"t":905,"dev_out":{"method":"audio.commit","payload":{"frames":50}}},
  {"t":905,"fake_asr":{"error":"audio_too_quiet","after_ms":40}},
  {"expect_srv_out":{"v":3,"type":"response","ok":false,"error":{"code":"asr_no_speech"}},"within_ms":300},
  {"expect_dev":{"conversation":"listening","followup":true},"within_ms":400}]}
```

The device-visible failure is `response_error()` in `gateway.rs`: `{"v":3,"type":"response","id":…,"ok":false,"error":{"code":"asr_no_speech","message":…}}`. `device.turn.failed` is `brain.emit` telemetry. It is not a frame the device receives. A second empty input in a row ends with `{"v":3,"type":"event","event":"session.expired","runtime":…,"code":"asr_retry_exhausted"}` (`gateway.rs` around the empty-input path). The firmware expect field is `followup`, matching the simulator snapshot.

- Firmware runner (FW-A line protocol in Phase 1; FW-C plus this JSON in Phase 4): plays `dev` events and server frames; asserts `expect_dev` and the frames the device emits.
- Server runner (SRV-A): plays `dev_out` frames; asserts `expect_srv_out` and timings.
- Anti-drift: `tools/test-contract` runs the server runner first, which records the frames the real server actually emitted to `trace.jsonl`; the firmware runner then replays that recorded server output into `brain_proto` and the runtime. The firmware is tested against what the current server sends, and the server against the frames the firmware spec says it sends (golden `dev_out`). The 64 `RA-ACC-*` rows become scenarios incrementally, starting with the ones that have timing budgets.

## 3. Gating without CI

AGENTS.md forbids GitHub CI. It does not mention `[skip ci]`. Recent commits still end with that trailer. Everything here is local:

- `tools/test-fast` is a wrapper over `tests/regression/run.py --only`, not a second runner. It selects the config lock, the firmware host tests, and the server subset that exists. Exit codes stay those of `run.py` (0 pass, 1 fail, 2 incomplete) and it writes the same report layout under `~/workspace/temp/esp-bot/regression/`. Do not publish a 60 s budget until it is measured. A pre-commit run of 20 s or less is plausible only for the firmware host tests plus the config lock. After a Rust edit, pre-push is a multi-minute run (planning estimate 2–4 minutes, not a measurement).
- Hooks via `git config core.hooksPath tools/githooks` are local and bypassable (`--no-verify`, or a clone that never ran the installer). Ship `tools/install-hooks`. `pre-commit` runs the firmware-host plus config-lock subset. `pre-push` runs `test-fast`. A `commit-msg` check for `[skip ci]` is advisory only.
- `tools/test-hil` (board required, skips with exit 2 and an explicit `not_run` if none): flash the HIL image only when the firmware hash changed, then run `hil.py`. Run before flashing a release image and before telling the owner the bug is fixed.
- Existing `tools/check-functional-regression.sh` stays the pre-merge full gate. `test-fast` is its edit-loop subset. Tier 3 acoustic and real-model runs keep their `not_run` handling.
- Optional later: a launchd job on the Mac running the full gate plus HIL nightly and writing the report. A GitHub self-hosted runner would contradict the no-CI rule and needs an owner decision.
- Phase 1b is what lets a cloud agent run Tier 0. Until both host runners build on Linux against an IDF 6.1 tree and a reconfigured `sdkconfig.h`, Tier 0 stays a Mac run.

## 4. Metrics and observability needed

- Device `@ev` lines and reason codes are compiled only when `CONFIG_BOT_AUDIO_TEST_EVENTS` is on. It is off in production images. Shapes, once that flag exists: `{"t":ms,"k":"state","from":"speaking","to":"waiting","why":"playback_done"}`, `{"k":"wake","r":"accepted|echo_tail|cooldown|not_ready|policy_unavailable|session_open","score":..}`, `{"k":"commit","frames":..,"dbfs":..,"voiced_ms":..}`, `{"k":"followup","armed":true,"window_ms":..}`, `{"k":"mn_policy","ok":false,"err":..,"retry":n}`. `bot_audio` already counts `suppressed_wakes`, `keyword_rejections`, and `afe_feed_rejections`. The new part is the reason code, and it does not ship in the production image. An `./firmware/idf.sh size` check compares the test image and the production image with a baseline stored in `budgets.json`.
- Server: add `wake_to_listening`, `commit_to_ack`, and `done_to_relisten` next to `first_sound_ms` in `server/bot-server/src-tauri/src/brain/latency.rs`, and an `idle_reason` log when a session ends right after an answer. Extend the existing percentile unit test. Do not call that a live-pipeline test.
- Readiness preflight (`tools/preflight`) reports whether routes are configured, models are loaded, the board is paired, and wake status is ready. It never prints or persists model keys. It runs on the `test-fast` pre-push path and fails the HIL tier before a missing key is mistaken for a latency result.

## 5. What would have caught today's bugs

| # | Bug | What actually catches it | Not sufficient |
|---|---|---|---|
| 1 | Follow-up default leaves the session after every answer | Phase 1 `answer-then-listen` only if the runner calls the production `bot_board_config()` path and there is no environment override. Expect `followup=true` and `conversation=waiting` from the snapshot. | A simulator that builds `bot_runtime_default_config()` and then sets its own flags. `automatic_followup` is not a symbol on this `main`. |
| 2 | Wake spent on a near-silent commit the Mac rejects | Session-options helper plus the onset-energy helper, and a server rig: one quiet commit is retried inside the open follow-up; two in a row end with `session.expired` / `asr_retry_exhausted`. | FW-B PCM alone, or a contract that expects `device.turn.failed`. |
| 3 | Wake blocked after playback | Kconfig / `sdkconfig.defaults` lock plus `bot_audio_wake_eligible()`, then the full FW-B rig and HIL. The eligible delay includes the tail, the DMA/AFE fence, the AFE reset, and `BOT_AUDIO_WAKE_DEBOUNCE_MS` (default 2000). | A Phase 1 `wake` in `simulator.c` (it never enters `bot_audio`). A `budgets.json` number by itself is tautological. The 2000 ms debounce can hide an 800 ms tail. The runtime debounce (default 1500) is a second gate. |
| 4 | MultiNet policy failure looks permanent | Specify the rule first: bounded backoff, never per frame; due on epoch or mode change and after AFE recovery. A `bot_audio_policy_retry_due()` helper plus a fake `set_policy` can land before the full rig. | The sentence "MultiNet never retries". On this `main` a failed update is not repeated every frame, and it is repeated when the epoch, the mode, or AFE recovery changes (`bot_audio.c:324`, `:972-990`). |
| 5 | Missing model keys → `all_routes_unavailable` | `tools/preflight` on the `test-fast` pre-push path (it never prints keys) plus a unit test that a managed route whose `api_key_env` is absent from `credential_envs` is skipped (`harness/turn.rs` `available_routes`). | A fake empty-routes test. That only checks the spoken line in `voice_lines.rs`. |

## 6. Rollout

Planning estimates below are not measurements.

| Phase | Work | Effort | Win |
|---|---|---|---|
| 1 | `tools/test-fast` wrapper and `tools/install-hooks`. `bot_board_config()` and `bot_audio_session_options_from_state()`, golden file, and `budgets.json` (Kconfig plus `sdkconfig.defaults`). `bot_audio_wake_eligible()` and `bot_audio_policy_retry_due()` registered in `firmware_host.py`. `expect` and `playback-done` on the line-oriented simulator. `tools/preflight`. Scenarios `answer-then-listen`, `stop`, and `re-wake while thinking`, registered in `tests/regression/scenarios.json`. | 2–3 days | Bug 1, if the production config path is what the scenario runs. The shape of bugs 3 and 4, without claiming the tail or the retry is done. |
| 1b | Linux port of `run-host-macos.sh` and `firmware_host.py`. Document the IDF 6.1 checkout and `idf.sh reconfigure`. | with Phase 1, not instead of it | Cloud agents can compile Tier 0. |
| 2 | Full FW-B rig: `bot_audio.c`, `bot_audio_afe.c`, fake codec / AFE / MultiNet commands, 2-channel default. | 4–6 days | Bugs 2 (device half), 3, and 4 on the real capture loop. |
| 3 | `FakeDevice` inside the Tauri test module, fake models, clock abstraction, SRV-B fault matrix. Scenarios `quiet-commit-retry` and the failure line. | about 3 days | Bug 2 end to end, bug 5's spoken line, a latency gate that is not `pause()` on `std::time::Instant`. |
| 4 | JSON scenario format, trace exchange, characterization tests, then the `brain_proto` split. | 5–7 days | Firmware and server stop drifting. |
| 5 | HIL image: own sdkconfig, inject with I2S pacing, `@ev` behind `CONFIG_BOT_AUDIO_TEST_EVENTS`, `hil.py`, `idf.sh size` gate. | 3–4 days | Measured wake / commit / relisten latency, still not echo. |
| 6 | `server.jsonl` replay converter, Mac nightly job, acceptance rows → scenarios. | ongoing | Field regressions become fixtures. |

Risks: the `brain_proto` split touches the largest, least-tested firmware file, so do it only after the Phase 1 helpers and FW-B are green, and re-check app size. Virtual-time budgets prove ordering and logic, not acoustics. Tier 3 remains the only evidence for wake accuracy and echo, as AGENTS.md already states. Echo and barge-in with a zero reference channel are Tier 3, not HIL. Start Phase 1 in a separate worktree from `24d1fe5`, and re-verify every line and default there before coding.

### Not covered

This framework does not, by itself, test:

- Barge-in and AEC / echo-tail measurement.
- The sleep / night schedule.
- Session ends for identity and privacy.
- RA-00 / RA-04 lead and task-result delivery.
- The presentation lease.
- Remote commands rejected while the runtime is not active, including `SET_EXPRESSION` (`BOT_COMMAND_REJECTED_PASSIVE` in `handle_command`, before the expression case).
- TTS streaming.
- The storage partition.
- Handling flaky tests.
- The rule that tests never print or persist model keys, beyond `tools/preflight` refusing to print them. The rest of the suite still needs that rule stated on each new test.
