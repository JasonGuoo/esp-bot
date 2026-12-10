# Lean 4 proofs for small pure logic

Run `formal/lean/check.sh`. It needs Lean 4.36.0 through elan (per-user
`~/.elan`), uses no Mathlib, and takes about 1 s warm. The script fails on
`sorry`, `admit` or `axiom` and prints the axioms of the main theorems (only the
standard `propext`, `Classical.choice` and `Quot.sound`).
`tools/regression/run_all.sh` runs it as the `lean` step.

These proofs cover pure functions that TLC handles poorly: unbounded strings and
arithmetic over u64. Concurrency (turn_gate, route racing, playback) stays in TLA+
under `formal/tla`.

| File | Rust code | Theorems |
| --- | --- | --- |
| `XiaodaiProofs/Splitter.lean` | `server/xiaodai-core/src/splitter.rs` `SentenceSplitter::boundary`/`push` | `boundary_progress` (a boundary is non-empty and inside the buffer, so `push` terminates), `boundary_forced` (text without HARD punctuation is split once `max(max_chars,8)` chars accumulate, so buffering is bounded), `boundary_forced_le_max` (a forced chunk is at most the limit), `split_lossless`, plus helper lemmas and `decide` spot checks |
| `XiaodaiProofs/PersonaResolution.lean` | `brain/persona/store.rs` `PersonaStore::load`/`reload` | `load_valid`, `load_first_valid` (Env > Override > Bundled precedence, earlier invalid sources recorded as fallbacks), `load_all_invalid` (compiled-in fallback, load is total), `reload_invalid_keeps`, `reload_valid`, `reload_sound`, `reload_agrees_with_load` |
| `XiaodaiProofs/RouteCooldown.lean` | `harness/routing.rs` `permits_route_change`, `RoutingState::record`, `classify` clamp | `permits_implies_cooldown` (no hot loop: a route left by fallback cools down ≥1 s), `default_bounded` (≤ 1 week), `clamp_bounds`, `no_replay_cancelled`, `no_replay_unknown_upstream`, `rate_limit_needs_opt_in`, `retry_not_before_failure` |

## Correspondence and limits

- The models are hand transcriptions, not extracted code. Each file's header lists
  what it abstracts away.
  - Splitter: character classes instead of chars, character positions instead of
    UTF-8 byte offsets, and no Markdown links.
  - Persona: `load_dir` validation is a Boolean.
  - Routing: provider text classification is an input.
- `server/xiaodai-core/tests/lean_correspondence.rs` runs the Lean `decide` spot
  checks against the real splitter. Persona behaviour is covered by
  `persona::store` unit tests and the offline e2e persona reload tests. Routing is
  covered by `harness::routing` unit tests and the OpenCode quota-fallback e2e.
- A documented divergence is checked as an `example`: a broken override makes
  `load` fall through to Bundled, while `reload` keeps the running snapshot.
- When the Rust code changes, update the Lean model and rerun `check.sh`.
