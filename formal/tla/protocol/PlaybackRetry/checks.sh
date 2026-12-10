python3 tests/regression/firmware_host.py
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/retry-missing-cancel" -config "$twin/MissingCancel.cfg" \
    "$twin/PlaybackRetry.tla" > "$scratch/retry-missing-cancel.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant NoBusyRetry is violated' "$scratch/retry-missing-cancel.log"; then
    cat "$scratch/retry-missing-cancel.log"
    exit 1
fi
echo 'Expected missing-cancel counterexample reproduced'
