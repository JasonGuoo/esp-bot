firmware/components/bot_runtime/tests/run-host-macos.sh reminders
firmware/components/bot_runtime/tests/run-host-macos.sh
onset_test=$(mktemp "${TMPDIR:-/tmp}/espbot-onset.XXXXXXXX")
trap 'rm -f "$onset_test"' EXIT
xcrun clang -std=c11 -Wall -Wextra -fsanitize=address,undefined -fno-sanitize-recover=all \
    firmware/components/bot_audio/tests/test_followup_vad.c -o "$onset_test"
"$onset_test"
