server_tests brain::fast_core::tests::third_segment_streams brain::voice_pipe::tests:: brain::media::endpoint_requires_speech brain::media::long_noise_after_real_voice
xcrun clang -std=c11 -Wall -Wextra -fsanitize=address,undefined firmware/components/bot_audio/tests/test_followup_vad.c -o "$scratch/voice_pipeline"
"$scratch/voice_pipeline"
result=0
java -Xmx512m -cp "$jar" tlc2.TLC -workers 1 -metadir "$scratch/voice-earliest" \
    -config "$twin/EarlyCommit.cfg" "$twin/VoicePipeline.tla" > "$scratch/voice-earliest.log" 2>&1 || result=$?
if [ "$result" -ne 12 ] || ! grep -q "Invariant Safe is violated" "$scratch/voice-earliest.log"; then
    cat "$scratch/voice-earliest.log"
    exit 1
fi
echo "Reproduced premature seal during soft resumption"
