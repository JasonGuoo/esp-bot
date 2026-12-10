# Offline full regression: `tools/regression/run_all.sh`

One command runs the whole local gate for bot-server and the bot with **no real
LLM**. Fixture-driven fakes stand in for every model:
- the OpenAI-compatible fast routes
- the OpenCode harness
- the Codex app-server (Luna)
- ASR/TTS and memory extraction

The fixtures are in `tests/fixtures/llm`; the fakes are in
`server/bot-server/src-tauri/src/testkit` and `tests/fakes`.

```sh
exec zsh -l -c 'tools/regression/run_all.sh'            # full, about 5.5 min warm
exec zsh -l -c 'tools/regression/run_all.sh --fast'     # no TLA+/builds/coverage, about 1.5 min
```

Options:
- `--fast`
- `--skip-coverage`
- `--skip-formal` (TLA+ and Lean)
- `--skip-builds` (console and IDF builds)
- `--no-guard` (debug only; the result says UNGUARDED)
- `--out DIR`

It exits 0 only when every step passes. The step table is printed and written to
`<out>/summary.md`. The default `<out>` is
`~/workspace/temp/esp-bot/regression-all/<time>/` (scratch under `~/workspace/temp/<project>/` per `~/workspace/README.md`), which is outside the checkout.
It holds:
- per-step logs
- the `tests/regression/run.py` evidence report (`run-py/report.md`)
- lcov and HTML coverage (`coverage/`)

## Steps

| Step | What runs |
| --- | --- |
| prerequisites | `cargo` must be the `~/.local/bin/cargo` wrapper. Runs `./firmware/idf.sh reconfigure` when `firmware/build/config/sdkconfig.h` is missing (the simulator needs it) |
| guard-selftest | proves the sandbox kills a connect to 192.0.2.1 (TEST-NET-1, never contacted), loopback works, and the tripwire logs a proxied call |
| fakes, recorder | contract tests of the fake model processes and the fixture recorder |
| regression | `tests/regression/run.py` steps suite, firmware, config-lock, server (incl. `brain::offline_e2e_tests`, simulator fixture scenarios, testkit), core (incl. `fixture_replay`, `lean_correspondence`), python, console, tla (all `formal/tla/*/*` twins with their code checks and mutant counterexamples), console-build, idf-build |
| lean | `formal/lean/check.sh` |
| coverage-server / -core | `cargo llvm-cov` (lib tests / all core tests) → JSON, lcov, HTML |
| coverage-python | stages the pinned coverage.py (`requirements-coverage.txt`) offline from the uv cache into the run temp dir, then runs it over local-models, the fakes and these tools. A staging failure is a FAIL with the reason, never a silent fallback |
| coverage-gate | `coverage_gate.py` against `coverage-thresholds.json` |
| network-guard | fails if the tripwire proxy logged any request |

## Network guard

Every step runs under `sandbox-exec -f tools/regression/network-guard.sb`. Any
outbound connection that is not loopback, a unix socket or mDNS is denied, and the
process gets SIGKILL. The runner also points `HTTP(S)_PROXY`/`ALL_PROXY` at
`net_tripwire.py` (`NO_PROXY` exempts loopback). That proxy logs `METHOD host` only,
never headers, bodies or keys, and answers 403. Any entry fails the run. The runner
also exports `XIAODAI_OFFLINE_REGRESSION=1`, which makes the recorder refuse to run.

## Test writes

The runner sets `TMPDIR` to `~/Xiaodai_Server/runtime/tmp/regression/<run>/` and
removes it at the end. Rust tests use `std::env::temp_dir()`, and the offline e2e
scratch lives in `~/Xiaodai_Server/runtime/tmp/offline-e2e/`.

## One-time setup

`tools/regression/setup.sh` needs network and is never run by `run_all.sh`. It
installs per-user tools:
- `cargo-llvm-cov` and llvm-tools
- the uv cache warmed with the pinned coverage.py (no persistent install; the version pin is
  `requirements-coverage.txt` in the repo, and `run_all.sh` copies it into the run temp dir)
- the TLA+ jar (checksum-verified) in `~/workspace/temp/esp-bot/tlaplus/1.7.4/`

Lean needs elan (`~/.elan`).

## Coverage thresholds

The thresholds in `coverage-thresholds.json` sit just under the measured values, so
any drop fails the gate. Raise them when coverage rises. Stable Rust has no branch
coverage, so regions stand in for branches. See `docs/testing/offline-regression.md`
for the numbers before and after.
