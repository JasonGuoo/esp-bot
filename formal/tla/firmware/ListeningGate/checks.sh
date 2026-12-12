firmware/components/bot_runtime/tests/run-host-macos.sh reminders
firmware/components/bot_runtime/tests/run-host-macos.sh
onset_test=$(mktemp "${TMPDIR:-/tmp}/espbot-onset.XXXXXXXX")
trap 'rm -f "$onset_test"' EXIT
xcrun clang -std=c11 -Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all \
    firmware/components/bot_audio/tests/test_followup_vad.c -o "$onset_test"
"$onset_test"

# A single loud frame followed by noisy VAD used to consume the activation.
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/single-click" -config "$twin/SingleClick.cfg" \
    "$twin/ListeningGate.tla" > "$scratch/single-click.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant NoImpulseStart is violated' "$scratch/single-click.log"; then
    cat "$scratch/single-click.log"
    exit 1
fi
cat "$scratch/single-click.log"
echo 'Expected single-click counterexample reproduced'

result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/sticky-vad" -config "$twin/StickyVad.cfg" \
    "$twin/ListeningGate.tla" > "$scratch/sticky-vad.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant QuietReleases is violated' "$scratch/sticky-vad.log"; then
    cat "$scratch/sticky-vad.log"
    exit 1
fi
cat "$scratch/sticky-vad.log"
echo 'Expected sticky-VAD counterexample reproduced'

result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/noise-reset" -config "$twin/NoiseReset.cfg" \
    "$twin/ListeningGate.tla" > "$scratch/noise-reset.log" 2>&1 || result=$?
if [ "$result" -ne 13 ] || ! grep -Fq 'Action property SparseProgress is violated' "$scratch/noise-reset.log"; then
    cat "$scratch/noise-reset.log"
    exit 1
fi
cat "$scratch/noise-reset.log"
echo 'Expected isolated-pulse counterexample reproduced'
