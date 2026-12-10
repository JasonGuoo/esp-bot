#!/bin/sh
# One-time, per-user installs for tools/regression/run_all.sh (needs network; never run by run_all).
set -eu
model_python=${ESPBOT_MODEL_PYTHON:-$HOME/Xiaodai_Server/engines/model-python/bin/python}
cargo llvm-cov --version >/dev/null 2>&1 || cargo install --locked cargo-llvm-cov
rustup component list --installed 2>/dev/null | grep -q llvm-tools || rustup component add llvm-tools-preview
# coverage.py goes to a cache directory, not into the model runtime's site-packages.
mkdir -p "$HOME/workspace/temp/esp-bot/pycov"
uv pip install --quiet --python "$model_python" --target "$HOME/workspace/temp/esp-bot/pycov" coverage
command -v lake >/dev/null 2>&1 || [ -x "$HOME/.elan/bin/lake" ] || echo "Install elan for the Lean step: https://github.com/leanprover/elan"
# Downloads and verifies the pinned TLA+ tools jar into ~/Library/Caches/esp-bot/tlaplus.
./tools/check-tla-twins.sh macos/RouteRace >/dev/null
echo "setup complete"
