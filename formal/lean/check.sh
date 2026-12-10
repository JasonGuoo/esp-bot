#!/bin/sh
# Build the Lean 4 proofs and reject sorry/admit/new axioms. Uses the per-user elan toolchain.
set -eu
cd "$(dirname "$0")"
lake=${LAKE:-$(command -v lake || echo "$HOME/.elan/bin/lake")}
[ -x "$lake" ] || { echo "lake not found; install elan (https://github.com/leanprover/elan)" >&2; exit 2; }
if grep -rnE '\b(sorry|admit)\b|^axiom ' XiaodaiProofs XiaodaiProofs.lean; then
    echo "Lean proofs contain sorry/admit/axiom" >&2
    exit 1
fi
log=$(mktemp "${TMPDIR:-/tmp}/lean-build.XXXXXX")
trap 'rm -f "$log"' EXIT
"$lake" build >"$log" 2>&1 || { cat "$log"; exit 1; }
if grep -q "declaration uses 'sorry'" "$log"; then cat "$log"; exit 1; fi
cat > "$log.lean" <<'LEAN'
import XiaodaiProofs
#print axioms Xiaodai.Splitter.boundary_progress
#print axioms Xiaodai.Splitter.boundary_forced
#print axioms Xiaodai.Splitter.boundary_forced_le_max
#print axioms Xiaodai.Persona.load_first_valid
#print axioms Xiaodai.Persona.reload_invalid_keeps
#print axioms Xiaodai.Routing.permits_implies_cooldown
LEAN
axioms=$("$lake" env lean "$log.lean" 2>&1); rm -f "$log.lean"
echo "$axioms"
if echo "$axioms" | grep -q 'sorryAx'; then echo "proof depends on sorry" >&2; exit 1; fi
theorems=$(grep -cE '^theorem ' XiaodaiProofs/*.lean | awk -F: '{s+=$2} END {print s}')
echo "Lean proofs OK ($theorems theorems)"
