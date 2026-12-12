server_tests \
  brain::gateway::tests::responsive_ \
  brain::tasks::tests::responsive_ \
  brain::task_delivery::tests::responsive_ \
  harness::tests::responsive_
if [ "$(uname -s)" = Darwin ]; then
  server_tests brain::gateway::tests::simulator::responsive_two_jobs
fi
for pair in WideSettle:OnlyAddressed WaitForJob:StopAvailable LateReturn:SpeechCurrent; do
    cfg=${pair%:*}
    result=0
    java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
        -metadir "$scratch/$cfg" -config "$twin/$cfg.cfg" "$twin/ResponsiveDelivery.tla" > "$scratch/$cfg.log" 2>&1 || result=$?
    if [ "$result" -ne 12 ] || ! grep -Fq "Invariant ${pair#*:} is violated" "$scratch/$cfg.log"; then
        cat "$scratch/$cfg.log"
        exit 1
    fi
    echo "Expected $cfg counterexample reproduced"
done
