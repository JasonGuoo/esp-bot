# Route racing: first token wins, losers cancelled, failover

Owner: `server/xiaodai-core/src/core.rs` (`plan`, `drive`), used by the brain's
fast core in `server/bot-server/src-tauri/src/brain/fast_core.rs`.

Run `./tools/check-tla-twins.sh macos/RouteRace`.

Model: N HTTP routes in configured order. `RouteRace.cfg` (N = 4) races every
route at t0 (`http_race_at_start = true`, the default). `Staggered.cfg` starts the
next route when the first-token timer fires, or at once after a failure. The
first route with visible text wins, and the others are cancelled. If the winner
fails after it has spoken, the turn ends with an error instead of switching routes
mid-answer; the brain then escalates to OpenCode. Routes may hang forever, and
only the turn timeout is fair.

Invariants:
- `AtMostOneSpeaker`: at most one route ever streams or finishes.
- `WinnerIsTheSpeaker` and `DoneHasWinner`: a done turn has a winner that finished.
- `NoLeakAfterEnd`: no attempt is still live once the turn has ended.
- `ErrorTriedEverything`: an error with no answer means every route was tried.

Liveness: `Terminates`: every turn ends (turn timeout, cancel, error or done).

Mutant: `MissingLoserCancel.cfg` (losers not cancelled) violates `NoLeakAfterEnd`.

Code correspondence: `server/xiaodai-core/tests/fixture_replay.rs` replays
`tests/fixtures/llm/route_race.json` against the core. The `offline_e2e_tests`
listed in `checks.sh` run the same fixture through `BrainHost::dispatch`.
Limits: no Luna (Codex) stage, and no latency-ranked reordering
(`health.rank`) or degraded dual mode.
