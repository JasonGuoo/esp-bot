server_tests brain::plain_audio::tests::queued_final_pair_does_not_claim_end_written_when_socket_fails brain::gateway::tests::playback_disconnect::normal_pcm_completion_keeps_receipt_order_and_allows_next_turn brain::gateway::tests::playback_disconnect::pcm_closed_after_written_end_waits_for_hardware_receipt brain::gateway::tests::playback_disconnect::closed_pcm_before_ready_or_during_send_is_fenced_and_next_turn_recovers brain::plain_audio::tests::local_tcp_transports_plain_pcm_and_rejects_tampering
server_tests brain::gateway::tests::pcm_recovers_late_ticks brain::gateway::tests::pcm_lead_is_bounded_to_one_hardware_queue_after_ready brain::plain_audio::tests::full_output_queue_keeps_the_final_frame_and_end_together
result=0
java -XX:+UseParallelGC -Xmx1g -cp "$jar" tlc2.TLC -workers 1 -metadir "$scratch/lost-after-queue" -config "$twin/LostAfterQueue.cfg" "$twin/PlaybackDisconnect.tla" > "$scratch/lost-after-queue.log" 2>&1 || result=$?
if [ "$result" -ne 13 ] || ! grep -Fq 'Temporal properties were violated' "$scratch/lost-after-queue.log"; then
    cat "$scratch/lost-after-queue.log"
    exit 1
fi
cat "$scratch/lost-after-queue.log"
echo 'Expected last-frame disconnect counterexample reproduced'
