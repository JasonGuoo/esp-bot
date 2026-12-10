server_tests brain::luna_tools::tests::contextual_reminders_keep_receipts_scope_and_cancellation_fences brain::luna_tools::tests::tool_scope_and_parameters_are_checked brain::gateway::tests::simulator::semantic_sleep_closes_only_current_activation
firmware/components/bot_runtime/tests/run-host-macos.sh runtime
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/sleep-missing-token" -config "$twin/MissingToken.cfg" \
    "$twin/SleepControl.tla" > "$scratch/sleep-missing-token.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant NoStaleControl is violated' "$scratch/sleep-missing-token.log"; then
    cat "$scratch/sleep-missing-token.log"
    exit 1
fi
cat "$scratch/sleep-missing-token.log"
echo 'Expected stale sleep counterexample reproduced'

result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/sleep-completed-ack" -config "$twin/CompletedAck.cfg" \
    "$twin/SleepControl.tla" > "$scratch/sleep-completed-ack.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant ControlAckIsNotCompletion is violated' "$scratch/sleep-completed-ack.log"; then
    cat "$scratch/sleep-completed-ack.log"
    exit 1
fi
cat "$scratch/sleep-completed-ack.log"
echo 'Expected premature control completion counterexample reproduced'
