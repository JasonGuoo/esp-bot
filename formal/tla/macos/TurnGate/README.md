# turn_gate: settings swap, household mutation and persona reload versus running turns

Owner: `server/bot-server/src-tauri/src/brain` (`Brain::reload`, `Brain::stop`,
household mutations in `rpc.rs`, `persona/store.rs`).

Run `./tools/check-tla-twins.sh macos/TurnGate`.

Model: turns hold the read side of the fair `turn_gate` RwLock. A swap
(`service.reload`, config swap, or a household memory mutation) cancels running
turns first, then takes the write side and bumps the configuration generation.
`persona.reload` swaps an immutable snapshot with no gate, and each turn captures
its snapshot at start. A turn may hang forever (Answer has no fairness), which
stands for a provider that never answers.

Invariants (TurnGate.cfg: 3 turns, 2 generations):
- `GateExclusive`: no reader while the writer applies a swap.
- `NoAnswerAcrossSwap`: an answered turn used the configuration it started with.
- `SnapshotPersona`: an answered turn used the persona snapshot it started with.
- `CancelledNeverAnswer`: a cancelled turn holds no guard.

Liveness: `SwapCompletes`: a requested swap always finishes, even when a turn hangs.
This holds only because the swap cancels before it waits (weak fairness on
cancellation, write acquisition and apply).

Mutants that `checks.sh` must reproduce:
- `MissingGate.cfg` (no write lock, no cancel) violates `NoAnswerAcrossSwap`.
- `MissingCancel.cfg` (waits for the gate without cancelling) violates
  `SwapCompletes`: a hung provider would block the reload forever.

Code correspondence: `offline_e2e_tests::a_settings_swap_never_overlaps_a_running_turn`,
`household_settings_mutation_waits_for_the_turn_gate` and the two persona reload
tests drive the real `BrainHost::dispatch` path with fixture-driven fakes.
Limits: the model abstracts the lock fairness and token propagation. It does not
model `api_key.save`'s `try_write`, which fails instead of waiting.
