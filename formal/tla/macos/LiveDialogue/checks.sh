server_tests brain::live_dialogue::tests:: brain::fast_core::tests::live_receipts_are_incremental_only_on_the_same_thread brain::fast_core::tests::spoken_opening_reaches_fresh_and_continuing_turns
if [ "$(uname -s)" = Darwin ]; then
    server_tests brain::gateway::tests::simulator::dialogue::receipt_ignores_progress_tasks_stale_tokens_and_captions_on_audio_path brain::gateway::tests::simulator::dialogue::live_context_survives_followup_but_not_close
fi
cargo test --offline --locked --manifest-path server/xiaodai-core/Cargo.toml --test codex_fake -- idle_primer reset_thread_starts
for pair in Unplayed:OnlyPlayed Leaked:Scope Late:PrimeFenced; do
    cfg=${pair%:*}
    result=0
    java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
        -metadir "$scratch/$cfg" -config "$twin/$cfg.cfg" "$twin/LiveDialogue.tla" > "$scratch/$cfg.log" 2>&1 || result=$?
    if [ "$result" -ne 12 ] || ! grep -Fq "Invariant ${pair#*:} is violated" "$scratch/$cfg.log"; then
        cat "$scratch/$cfg.log"
        exit 1
    fi
    echo "Expected $cfg counterexample reproduced"
done
