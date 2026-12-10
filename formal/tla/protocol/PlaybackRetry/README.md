# Playback cancellation followed by input retry

Physical sequence on 2026-12-05: barge-in → hardware cancelled → missing-prefix
retry → WAIT_NEXT + followup_armed → skipped assistant.cancel → session_busy.
The receipt releases playback but does not imply the old Mac producer ended.

Run `./tools/check-tla-twins.sh protocol/PlaybackRetry`. Normal completion,
retry before/after receipt, Stop, stale DONE and failed sends are modelled.
`MissingCancel.cfg` must reproduce `NoBusyRetry` failure. The C regression calls
production `turn_handoff.h`, including sticky abnormal completion and stale
receipts. This finite model assumes ordered control delivery; it does not prove
AEC correctness or validate a deployed Mac binary.
