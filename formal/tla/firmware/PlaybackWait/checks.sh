xcrun clang -std=c11 -Wall -Wextra -Werror -fsanitize=address,undefined -fno-sanitize-recover=all \
    firmware/components/bot_audio/tests/test_playback_wait.c -o "$scratch/check-playback-wait"
"$scratch/check-playback-wait"
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/two-seconds" -config "$twin/TwoSeconds.cfg" \
    "$twin/PlaybackWait.tla" > "$scratch/two-seconds.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant TolerateReadyDelay is violated' "$scratch/two-seconds.log"; then
    cat "$scratch/two-seconds.log"
    exit 1
fi
cat "$scratch/two-seconds.log"
echo 'Expected first-frame timeout counterexample reproduced'
