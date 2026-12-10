server_tests brain::gateway::tests::empty_audio_is_silent_with_one_retry_and_fresh_activation_resets_it brain::gateway::tests::consecutive_empty_input_ends_after_one_retry_but_other_failures_reset_it brain::voice_lines::tests::failures_map_to_in_character_lines_or_stay_captions brain::gateway::segments::tests::a_failed_turn_becomes_one_spoken_in_character_segment
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 -metadir "$scratch/spoken-empty" -config "$twin/SpokenFailure.cfg" "$twin/SilentInputRetry.tla" > "$scratch/spoken-empty.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant NoFailureSpeech is violated' "$scratch/spoken-empty.log"; then
    cat "$scratch/spoken-empty.log"
    exit 1
fi
cat "$scratch/spoken-empty.log"
echo 'Expected spoken-empty-input counterexample reproduced'
