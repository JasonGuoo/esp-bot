server_tests live_speech_freezes_only_an_ordered_independent_prefix \
    fake_device_hears_a_six_sentence_story_with_dialogue_without_gaps \
    a_busy_speaker_lane_leaves_foreground_asr_available slow_ack_respects_wake_and_recent_speech
server_tests cold_turn_reuses_idle_models_without_waiting robot_stop_kills_owned_descendants_and_fences_old_generation
server_tests short_wait_lines_leave_room_for_the_first_answer neutral_lines_do_not_exhaust_the_no_repeat_window routes_mirror_the_enabled_harness_routes_and_network_choice
server_tests spoken_opening_reaches_fresh_and_continuing_turns
server_tests signoff_or_unbounded_audio_never_occupies_the_speaker voice_socket_sends_small_writes_without_nagle local_tcp_transports_plain_pcm_and_rejects_tampering tool_scope_and_parameters_are_checked
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 \
    -metadir "$scratch/old-ack" -config "$twin/LongOrSignoff.cfg" \
    "$twin/ReplyTiming.tla" > "$scratch/old-ack.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -Fq 'Invariant CompatibleAck is violated' "$scratch/old-ack.log"; then
    cat "$scratch/old-ack.log"
    exit 1
fi
echo 'Expected unguarded acknowledgement counterexample reproduced'
