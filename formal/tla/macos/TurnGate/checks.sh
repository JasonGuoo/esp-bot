server_tests \
    brain::offline_e2e_tests::a_settings_swap_never_overlaps_a_running_turn \
    brain::offline_e2e_tests::household_settings_mutation_waits_for_the_turn_gate \
    brain::offline_e2e_tests::persona_reload_mid_turn_keeps_the_snapshot_and_the_next_turn_uses_the_new_persona \
    brain::offline_e2e_tests::invalid_persona_edit_is_rejected_and_turns_keep_the_current_persona
for mutant in MissingGate:12:'Invariant NoAnswerAcrossSwap is violated' MissingCancel:13:'Temporal properties were violated'; do
    cfg=${mutant%%:*} rest=${mutant#*:}
    want=${rest%%:*} message=${rest#*:}
    result=0
    java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
        -metadir "$scratch/turngate-$cfg" -config "$twin/$cfg.cfg" \
        "$twin/TurnGate.tla" > "$scratch/turngate-$cfg.log" 2>&1 || result=$?
    if [ "$result" -ne "$want" ] || ! grep -Fq "$message" "$scratch/turngate-$cfg.log"; then
        cat "$scratch/turngate-$cfg.log"
        exit 1
    fi
    echo "Expected $cfg counterexample reproduced"
done
