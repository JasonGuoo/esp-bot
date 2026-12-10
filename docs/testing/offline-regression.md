# Offline regression: inventory, gaps and results (2026-12-10)

Goal: run the full regression of bot-server (Tauri app plus the vendored
`xiaodai-core`) and the bot (firmware host tests and the `tools/sim-bot` device
simulator) with no real LLM. The regression must be measurable (coverage) and
backed by TLA+ (TLC) and Lean where that is worth it.
Entry point: `tools/regression/run_all.sh` (see `tools/regression/README.md`).

## Inventory before this work (main @ 9e51c31)

| Area | What existed |
| --- | --- |
| Gate | `tests/regression/run.py` with steps suite/firmware/config-lock/server/core/python/console/tla/console-build/idf-build and a scenario catalogue (`scenarios.json`, 125 rows). Wrappers: `tools/check-functional-regression.sh`, `tools/test-fast` |
| bot-server lib | 286 tests (269 run + 17 ignored live/opt-in). 10 simulator tests failed locally (BrokenPipe) because `firmware/build/config/sdkconfig.h` was missing |
| xiaodai-core | 39 unit tests, `codex_fake.rs` (38, in-process Codex app-server fake), `mock_server.rs` (19, raw SSE mock) |
| firmware | 27 host cases (`firmware_host.py`) |
| Python | 57 local-models cases. Console: 8 node tests |
| TLA+ | 23 twins in `formal/tla/{firmware,macos,protocol}`. 5 `checks.sh` files used `rg`, which is not on PATH in the runner, so `SilentInputRetry` failed |
| Lean | none |

## Gaps found

1. **No reusable LLM mocks at the brain level.** The simulator tests used one-off
   inline axum models, and nothing faked the OpenCode harness, so tool tasks,
   handoff and quota fallback could not run offline. The Codex fake lived only
   inside core tests.
2. **No end-to-end tests through `BrainHost::dispatch`** (the `companion_request`
   path) for these cases:
   - route racing and failover with the real brain
   - cancel and barge-in against a hung provider
   - persona reload mid-session
   - settings swap and household mutation against a running turn (`turn_gate`)
   - ASR/TTS worker flow
   - memory extraction
   - Luna tool call and failure fallback
3. **No guard against provider calls.** A test could reach the network silently.
4. **No coverage measurement and no threshold.**
5. **No formal model** of `turn_gate` serialization or first-token route racing.
   Barge-in and playback were already modelled (InterruptCapture, TurnPlayback,
   PlaybackDisconnect, PlaybackRetry).
6. **Environment fragility.** The simulator needs `sdkconfig.h`, and the TLA+ checks needed `rg`.
7. **No single entry point** that runs everything with a pass/fail summary.

## What was added

- **Fixtures** (`tests/fixtures/llm`, format `xiaodai-llm-fixture/1`, see its README): 5 scripts covering:
  - chat
  - route race
  - OpenCode tools and quota
  - Codex/Luna
  - local models
- **Testkit** (`server/bot-server/src-tauri/src/testkit`, `#[cfg(test)]`):
  - `FakeChat` (OpenAI SSE: stream, handoff, HTTP error, hang, truncated, provider error)
  - `FakeOpenCode` (the V2 API subset the harness uses, with basic auth and SSE events)
  - a Codex app-server connector
  - fixture validation tests
  - `FastCore::use_loopback_routes` (test-only)
- **Fake processes** (`tests/fakes/local-models`): JSONL ASR/TTS worker and memory extractor, plus contract tests.
- **Offline e2e** (`brain/offline_e2e_tests.rs`, 19 tests) through `BrainHost::dispatch`:
  - chat and context
  - tool pre-route
  - 〔转交〕 handoff
  - OpenCode quota fork fallback
  - race (fast beats slow, loser cancelled)
  - failover (broken/provider-error/hung)
  - staggered start
  - truncated stream escalation
  - all routes failing → OpenCode
  - cancel of a hung turn
  - persona reload mid-turn and invalid persona edit
  - settings swap via `service.reload` during a hung turn
  - household mutation during a turn
  - ASR/TTS and no_speech
  - background memory extraction
  - Luna tool call
  - Luna failure → OpenCode
- **Simulator fixture scenarios** (`gateway/simulator_test.rs::fixture_scenarios`, 3 tests):
  - a device turn answered from the fixture
  - device stop barging in on a hung provider, then a fresh wake
  - Luna sleep fixture putting the device to sleep
- **Core fixture replay** (`xiaodai-core/tests/fixture_replay.rs`, 3 tests) and Lean
  correspondence tests (`lean_correspondence.rs`, 6 tests).
- **Recorder** `tools/regression/record_llm_fixture.py`: opt-in, refuses in CI and in the guarded run.
- **TLA+**: `macos/TurnGate`, `macos/RouteRace` (below).
  - `rg` → `grep -F` in 5 checks.
- **Lean**: `formal/lean` (below).
- **Catalogue**: rows BOT-122 to BOT-132 in `scenarios.json` / `SCENARIOS.md`.
- **Runner**: `tools/regression/run_all.sh` with the network guard, coverage gate and summary.

## Coverage (cargo-llvm-cov 0.9.4 on stable, coverage.py 7.18)

| Scope | Before | After | Threshold |
| --- | --- | --- | --- |
| bot-server lib, lines | 71.31% (15498/21734) | **75.01%** (16809/22410) | 74% |
| bot-server lib, regions (branch proxy) | 65.59% | **68.82%** | 68% |
| bot-server lib, functions | 65.35% | **68.88%** | 68% |
| xiaodai-core, lines | 68.30% (2788/4082) | 68.32% (2789/4082) | 68% |
| xiaodai-core, regions / functions | 65.39% / 67.21% | 65.42% / 67.21% | 65% / 67% |
| Python, lines (local-models only) | 37.94% (not gated before) | 37.94% | — |
| Python, all measured lines (local-models + fakes + tools) | — | 36.22%, branches 27.32% | 35% |

Notes:
- The "before" Rust numbers were measured on 9e51c31 with `sdkconfig.h` in place,
  so the 10 simulator tests were passing.
- The bot-server denominator grew because the testkit is test-only code compiled into the lib.
- Core's new tests replay paths already covered by `mock_server.rs`. Their value
  is that the fixture semantics and the TLA+/Lean models stay tied to the code;
  coverage barely moves.
- The fake model processes run as subprocesses, which coverage.py does not trace,
  so their lines look low.
- HTML and lcov reports are kept outside the repo in
  `~/workspace/temp/esp-bot/regression-all/<run>/coverage/`.

## TLA+ (TLC 1.7.4, `tools/check-tla-twins.sh`, run as the `tla` step)

All 25 twins pass. The new ones:

| Model | Config | States (generated / distinct, depth) | Properties |
| --- | --- | --- | --- |
| `macos/TurnGate` | `TurnGate.cfg` (3 turns, 2 generations) | 23 940 / 16 629, depth 15 | invariants TypeOK, GateExclusive, NoAnswerAcrossSwap, SnapshotPersona, CancelledNeverAnswer; liveness SwapCompletes |
| | `MissingGate.cfg` (mutant) | violates NoAnswerAcrossSwap (exit 12), as required | |
| | `MissingCancel.cfg` (mutant) | violates SwapCompletes (exit 13), as required | |
| `macos/RouteRace` | `RouteRace.cfg` (4 routes, race at start) | 223 / 206, depth 6 | TypeOK, AtMostOneSpeaker, WinnerIsTheSpeaker, DoneHasWinner, NoLeakAfterEnd, ErrorTriedEverything; liveness Terminates |
| | `Staggered.cfg` (4 routes, first-token timer) | 316 / 287, depth 7 | same |
| | `MissingLoserCancel.cfg` (mutant) | violates NoLeakAfterEnd (exit 12), as required | |

Each `checks.sh` also runs the matching Rust tests by exact name. Barge-in and
playback disconnect/retry were not modelled again; the existing InterruptCapture,
TurnPlayback, PlaybackDisconnect, PlaybackRetry and SleepControl twins cover them
and now pass in the runner. `docs/specs/household-companion/tla/TurnPlayback.tla`
is an older, unregistered copy and is left as is.

## Lean 4 (4.36.0, no Mathlib, `formal/lean/check.sh`)

26 theorems, with no `sorry`/`admit`/`axiom`:
- **Splitter**: `boundary_progress`, `boundary_forced`, `boundary_forced_le_max`,
  `split_lossless`, plus helper lemmas.
- **PersonaResolution**: `load_valid`, `load_first_valid`, `load_all_invalid`,
  `reload_invalid_keeps`, `reload_valid`, `reload_sound`, `reload_agrees_with_load`.
- **RouteCooldown**: `permits_implies_cooldown`, `default_bounded`, `clamp_bounds`,
  `no_replay_cancelled`, `no_replay_unknown_upstream`, `rate_limit_needs_opt_in`,
  `retry_not_before_failure`.

Correspondence and abstractions are in `formal/lean/README.md`. Concurrency is
deliberately left to TLA+. Classification from provider text (`classify`) and
Markdown links in the splitter are not modelled.

## Run time (this Mac, warm caches)

- Full `run_all.sh`: 317 s (about 5.5 min; the first run with a cold IDF build took 386 s). Most of it is TLA+ (~3 min, each twin re-runs
  its Rust checks), the server tests (~45 s), the IDF build (6–65 s) and coverage (~55 s). The last green run had 104 catalogue scenarios passed and 32 not_run; all 32 are acceptance/deferred rows that need real hardware, real models or people.
- `--fast`: about 1.5 min.
