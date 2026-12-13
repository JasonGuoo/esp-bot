server_tests brain::media::tests:: brain::gateway::tests::authenticated_tls_session_opens_and_unauthorized_upgrade_fails brain::gateway::tests::missing_frame_320_times_out_then_next_turn_accepts_a_late_tail

seal_test=$(mktemp "$scratch/seal.XXXXXXXX")
xcrun clang -std=c11 -Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all \
    firmware/components/brain_link/tests/test_turn_handoff.c -o "$seal_test"
"$seal_test"
for size in ShortQueue PartialWrite; do
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/$size" -config "$twin/$size.cfg" \
    "$twin/UtteranceCommit.tla" > "$scratch/$size.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant QueueFits is violated' "$scratch/$size.log"; then
    cat "$scratch/$size.log"
    exit 1
fi
echo 'Expected prefix and blocked writer counterexample reproduced'
done
