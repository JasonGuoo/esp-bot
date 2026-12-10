#!/bin/sh
# One-time, per-user installs for tools/regression/run_all.sh (needs network; never run by run_all).
set -eu
model_python=${ESPBOT_MODEL_PYTHON:-$HOME/Xiaodai_Server/engines/model-python/bin/python}
cargo llvm-cov --version >/dev/null 2>&1 || cargo install --locked cargo-llvm-cov
rustup component list --installed 2>/dev/null | grep -q llvm-tools || rustup component add llvm-tools-preview
# Pre-warm the uv cache with the pinned coverage.py (tools/regression/requirements-coverage.txt) into
# a throwaway directory. run_all.sh stages it offline into its own run temp dir on every run, so no
# persistent coverage.py install is kept.
warm=$(mktemp -d "${TMPDIR:-/tmp}/espbot-pycov-warm.XXXXXXXX")
uv pip install --quiet --python "$model_python" --target "$warm" -r "$(dirname "$0")/requirements-coverage.txt"
rm -rf "$warm"
command -v lake >/dev/null 2>&1 || [ -x "$HOME/.elan/bin/lake" ] || echo "Install elan for the Lean step: https://github.com/leanprover/elan"
# Downloads and verifies the pinned TLA+ tools jar into ~/workspace/temp/esp-bot/tlaplus.
./tools/check-tla-twins.sh macos/RouteRace >/dev/null
echo "setup complete"
