#!/bin/bash
# One entry point for the offline full regression of bot-server and the bot.
# No real LLM: every model is a fixture-driven fake (tests/fixtures/llm). A network
# guard kills any non-loopback connection, and a tripwire proxy logs proxied calls.
#
# Run from a login shell so the ~/.local/bin/cargo wrapper is used:
#   exec zsh -l -c 'tools/regression/run_all.sh [options]'
# Options:
#   --fast            skip the slow parts: TLA+ twins, console/IDF builds, coverage
#   --skip-coverage   no cargo-llvm-cov / coverage.py
#   --skip-formal     no TLA+ (TLC) and no Lean
#   --skip-builds     no console-build / idf-build
#   --no-guard        run without the sandbox (debug only; the run is marked UNGUARDED)
#   --out DIR         report directory (default ~/workspace/temp/esp-bot/regression-all/<time>)
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT"
FAST=0 COVERAGE=1 FORMAL=1 BUILDS=1 GUARD=1 OUT=""
while [ $# -gt 0 ]; do
    case "$1" in
        --fast) FAST=1; COVERAGE=0; BUILDS=0 ;;
        --skip-coverage) COVERAGE=0 ;;
        --skip-formal) FORMAL=0 ;;
        --skip-builds) BUILDS=0 ;;
        --no-guard) GUARD=0 ;;
        --out) OUT=$2; shift ;;
        -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

STAMP=$(date +%Y%m%dT%H%M%S)
OUT=${OUT:-$HOME/workspace/temp/esp-bot/regression-all/$STAMP}
case "$OUT" in "$ROOT"/*) echo "report directory must be outside the checkout" >&2; exit 2 ;; esac
mkdir -p "$OUT/coverage"
# Every test write goes under the runtime tmp area (std::env::temp_dir honours TMPDIR).
RUN_TMP="$HOME/Xiaodai_Server/runtime/tmp/regression/$STAMP-$$"
mkdir -p "$RUN_TMP"
export TMPDIR="$RUN_TMP/" XIAODAI_OFFLINE_REGRESSION=1 RUST_BACKTRACE=1
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Library/Developer/CommandLineTools}"
export PATH="$HOME/.local/bin:$HOME/.elan/bin:$PATH"
MODEL_PYTHON=${ESPBOT_MODEL_PYTHON:-$HOME/Xiaodai_Server/engines/model-python/bin/python}
# coverage.py is pinned in the repo and staged per run into the run temp dir (removed at exit);
# there is no persistent install.
COV_PIN="$ROOT/tools/regression/requirements-coverage.txt"
PYCOV="$RUN_TMP/pycov"
SUMMARY="$OUT/summary.tsv"; : > "$SUMMARY"
STARTED=$(date +%s)
TRIPWIRE_PID=""

cleanup() {
    if [ -n "$TRIPWIRE_PID" ]; then kill "$TRIPWIRE_PID" 2>/dev/null; wait "$TRIPWIRE_PID" 2>/dev/null; fi
    rm -rf "$RUN_TMP"
}
trap cleanup EXIT

record() { printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" >> "$SUMMARY"; printf '%-18s %-8s %5ss  %s\n' "$1" "$2" "$3" "$4"; }

# run NAME CMD... : log to $OUT/NAME.log, under the network guard.
run() {
    local name=$1; shift
    local t0=$(date +%s) code=0
    if [ "$GUARD" = 1 ]; then
        sandbox-exec -f "$ROOT/tools/regression/network-guard.sb" "$@" > "$OUT/$name.log" 2>&1 || code=$?
    else
        "$@" > "$OUT/$name.log" 2>&1 || code=$?
    fi
    local status=PASS note="$OUT/$name.log"
    [ $code -ne 0 ] && status=FAIL
    [ $code -eq 137 ] && note="killed (SIGKILL: network guard?) $note"
    record "$name" "$status" $(( $(date +%s) - t0 )) "$note"
    return $code
}
skip() { record "$1" SKIP 0 "$2"; }

# ---- prerequisites (outside the guard; local only) ----
command -v cargo >/dev/null && [ "$(command -v cargo)" = "$HOME/.local/bin/cargo" ] \
    || { echo "cargo must resolve to ~/.local/bin/cargo (run via: exec zsh -l -c ...)" >&2; exit 2; }
if [ ! -f firmware/build/config/sdkconfig.h ]; then
    echo "firmware/build/config/sdkconfig.h missing: running ./firmware/idf.sh reconfigure"
    ./firmware/idf.sh reconfigure > "$OUT/reconfigure.log" 2>&1 \
        || { record prerequisites FAIL 0 "$OUT/reconfigure.log"; exit 1; }
fi
for tool in java python3 sandbox-exec; do command -v "$tool" >/dev/null || { echo "missing $tool" >&2; exit 2; }; done

# ---- network guard ----
if [ "$GUARD" = 1 ]; then
    : > "$OUT/tripwire.log"
    python3 tools/regression/net_tripwire.py "$OUT/tripwire.log" "$RUN_TMP/tripwire.port" &
    TRIPWIRE_PID=$!
    for _ in $(seq 50); do [ -s "$RUN_TMP/tripwire.port" ] && break; sleep 0.1; done
    PORT=$(cat "$RUN_TMP/tripwire.port")
    export HTTP_PROXY="http://127.0.0.1:$PORT" HTTPS_PROXY="http://127.0.0.1:$PORT" ALL_PROXY="http://127.0.0.1:$PORT"
    export http_proxy=$HTTP_PROXY https_proxy=$HTTPS_PROXY all_proxy=$ALL_PROXY
    export NO_PROXY="127.0.0.1,localhost,::1" no_proxy="127.0.0.1,localhost,::1"
    # Self-test. 192.0.2.1 is TEST-NET-1 (never routed), so no real host is contacted.
    t0=$(date +%s); ok=1
    code=$( (sandbox-exec -f tools/regression/network-guard.sb /usr/bin/curl -s --noproxy '*' --max-time 3 https://192.0.2.1/ >/dev/null 2>&1; echo $?) 2>/dev/null)
    [ "$code" = 137 ] || { ok=0; echo "guard self-test: external connect was not killed"; }
    sandbox-exec -f tools/regression/network-guard.sb /usr/bin/curl -s --noproxy '*' --max-time 3 -o /dev/null "http://127.0.0.1:$PORT/selftest" \
        || { ok=0; echo "guard self-test: loopback blocked"; }
    sandbox-exec -f tools/regression/network-guard.sb /usr/bin/curl -s --max-time 3 -o /dev/null https://selftest.invalid/ >/dev/null 2>&1
    grep -q 'CONNECT selftest.invalid:443' "$OUT/tripwire.log" || { ok=0; echo "guard self-test: proxy tripwire did not log"; }
    : > "$OUT/tripwire.log"
    if [ $ok = 1 ]; then record guard-selftest PASS $(( $(date +%s) - t0 )) "sandbox kills external connects; tripwire logs proxied calls"
    else record guard-selftest FAIL 0 "see output above"; exit 1; fi
else
    record guard-selftest SKIP 0 "UNGUARDED run (--no-guard)"
fi

# ---- fakes and recorder contracts ----
run fakes python3 -m unittest discover -s tests/fakes/local-models -p 'test_*.py' -v
run recorder python3 -m unittest discover -s tools/regression -p 'test_*.py' -v

# ---- the existing evidence gate (tests/regression/run.py), now including the offline e2e ----
STEPS="suite,firmware,config-lock,server,core,python,console"
[ "$FORMAL" = 1 ] && [ "$FAST" = 0 ] && STEPS="$STEPS,tla"
[ "$BUILDS" = 1 ] && STEPS="$STEPS,console-build,idf-build"
run regression python3 tests/regression/run.py --only "$STEPS" --subset-ok --report-dir "$OUT/run-py" --model-python "$MODEL_PYTHON"
[ "$FORMAL" = 1 ] && [ "$FAST" = 1 ] && skip tla "--fast"
[ "$FORMAL" = 0 ] && skip tla "--skip-formal"

# ---- Lean ----
if [ "$FORMAL" = 1 ]; then run lean formal/lean/check.sh; else skip lean "--skip-formal"; fi

# ---- coverage ----
if [ "$COVERAGE" = 1 ]; then
    if command -v cargo-llvm-cov >/dev/null || cargo llvm-cov --version >/dev/null 2>&1; then
        cov_rust() {  # name manifest extra...
            local name=$1 manifest=$2; shift 2
            cargo llvm-cov clean --manifest-path "$manifest" --profraw-only >/dev/null 2>&1
            cargo llvm-cov --offline --locked --manifest-path "$manifest" --no-report "$@" -- --test-threads=4 &&
            cargo llvm-cov report --manifest-path "$manifest" --json --summary-only --output-path "$OUT/coverage/$name.json" &&
            cargo llvm-cov report --manifest-path "$manifest" --lcov --output-path "$OUT/coverage/$name.lcov" &&
            cargo llvm-cov report --manifest-path "$manifest" --html --output-dir "$OUT/coverage/$name-html"
        }
        export -f cov_rust; export OUT
        run coverage-server bash -c 'cov_rust server server/bot-server/src-tauri/Cargo.toml --lib'
        run coverage-core bash -c 'cov_rust core server/xiaodai-core/Cargo.toml'
    else
        skip coverage-rust "cargo-llvm-cov not installed (tools/regression/setup.sh)"
    fi
    stage_log="$OUT/coverage-stage.log"; stage_err=""
    if ! command -v uv >/dev/null; then stage_err="uv not found on PATH"
    elif [ ! -x "$MODEL_PYTHON" ]; then stage_err="model python missing: $MODEL_PYTHON"
    elif ! uv pip install --offline --quiet --python "$MODEL_PYTHON" --target "$PYCOV" -r "$COV_PIN" > "$stage_log" 2>&1; then
        stage_err="offline staging of $(sed -n 's/^\([^#[:space:]][^#]*\).*/\1/p' "$COV_PIN" | xargs) from the uv cache failed (see $stage_log); pre-warm with tools/regression/setup.sh"
    elif ! PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage --version >> "$stage_log" 2>&1; then
        stage_err="staged coverage.py does not run (see $stage_log)"
    fi
    if [ -z "$stage_err" ]; then
        export PYCOV MODEL_PYTHON ROOT
        run coverage-python bash -c '
            set -e; data="$OUT/coverage/.python.cov"; rm -f "$data"
            src="$ROOT/server/bot-server/local-models,$ROOT/tests/fakes/local-models,$ROOT/tools/regression"
            cd "$ROOT/server/bot-server/local-models"
            PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage run --data-file="$data" --branch --source="$src" "$ROOT/tests/regression/python_local.py"
            cd "$ROOT"
            PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage run --data-file="$data" -a --branch --source="$src" -m unittest discover -s tests/fakes/local-models -p "test_*.py"
            PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage run --data-file="$data" -a --branch --source="$src" -m unittest discover -s tools/regression -p "test_*.py"
            PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage json --data-file="$data" -o "$OUT/coverage/python.json"
            PYTHONPATH="$PYCOV" "$MODEL_PYTHON" -m coverage html --data-file="$data" -d "$OUT/coverage/python-html"'
    else
        record coverage-python FAIL 0 "$stage_err"
    fi
    run coverage-gate python3 tools/regression/coverage_gate.py "$OUT/coverage"
else
    skip coverage "--fast/--skip-coverage"
fi

# ---- network tripwire verdict ----
if [ "$GUARD" = 1 ]; then
    if [ -s "$OUT/tripwire.log" ]; then record network-guard FAIL 0 "attempted network calls: $OUT/tripwire.log"
    else record network-guard PASS 0 "no proxied network call attempted"; fi
fi

TOTAL=$(( $(date +%s) - STARTED ))
FAILED=$(awk -F'\t' '$2=="FAIL"{print $1}' "$SUMMARY" | tr '\n' ' ')
{
    echo "# Offline regression $STAMP"; echo
    echo "Revision: $(git rev-parse --short HEAD); guard: $([ "$GUARD" = 1 ] && echo on || echo OFF); total ${TOTAL}s"; echo
    echo "| Step | Status | Seconds | Notes |"; echo "| --- | --- | ---: | --- |"
    awk -F'\t' '{printf "| %s | %s | %s | %s |\n", $1, $2, $3, $4}' "$SUMMARY"
    [ -f "$OUT/coverage/summary.md" ] && { echo; sed 1d "$OUT/coverage/summary.md"; }
} > "$OUT/summary.md"
echo
echo "Total ${TOTAL}s. Report: $OUT/summary.md"
if [ -n "$FAILED" ]; then echo "RESULT: FAIL ($FAILED)"; exit 1; fi
[ "$GUARD" = 1 ] || { echo "RESULT: PASS (UNGUARDED)"; exit 0; }
echo "RESULT: PASS"
