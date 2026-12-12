server_tests brain::gateway::interruption::tests:: brain::gateway::tests::playback_disconnect::confirmed_speech_over_wss_does_not_cancel_or_consume_playback
python3 tests/regression/firmware_host.py
# Keep the pre-fix failures executable, rather than only describing them.
for fault in LocalOnly DroppedPrefix LateReference RetrySuffix; do
    result=0
    java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
        -metadir "$scratch/interrupt-$fault" \
        -config "$twin/$fault.cfg" "$twin/InterruptCapture.tla" \
        > "$scratch/interrupt-$fault.log" 2>&1 || result=$?
    case "$fault" in
        DroppedPrefix|RetrySuffix) invariant=WholePrefix ;;
        LocalOnly) invariant=OnlyConfirmedSpeech ;;
        LateReference) invariant=EarlyOnsetKept ;;
    esac
    if [ "$result" -ne 12 ] || ! grep -Fq "Invariant $invariant is violated" "$scratch/interrupt-$fault.log"; then
        cat "$scratch/interrupt-$fault.log"
        echo "Expected $fault counterexample was not reproduced" >&2
        exit 1
    fi
    echo "Expected $fault counterexample reproduced ($invariant)"
done
