# Interrupted capture

Runtime reserves the next turn token while an authorized session is speaking.
AEC frames are born under this future token, never relabelled from the old turn.
Only acceptance of the matching playback/token adopts the buffer. Stop revokes
it; delayed old receipts cannot reopen it. Prefix overflow fails the input rather
than submitting its suffix as a whole question.

Run `./tools/check-tla-twins.sh protocol/InterruptCapture`. The associated real C
regressions exercise runtime adoption/stale events/Stop and partial onset ring
copies, protected overflow and zeroing. `DroppedPrefix.cfg` reproduces the
counterexample Onset → Adopt → Deliver with the first word missing.
`LateReference.cfg` reproduces onset before reference settling: the previous
coupled gate discarded that prefix. Both counterexamples run with the normal
entry point and must violate their named invariant. The corrected model keeps
an authorized candidate before settling, requires settling before adoption,
and invalidates the candidate on reference loss. C regressions cover clipping,
read stalls, stale reference, playback stop and exact freshness boundaries.

`LocalOnly.cfg` reproduces adoption from local evidence alone and must
violate OnlyConfirmedSpeech. The corrected model requires Mac confirmation
for the matching offer. The implementation also tests keyboard pulses, empty
or partial text, known playback echo, stale responses and a real TLS round trip
with a stub transcript. Confirmation does not cancel playback on the server.
The offer abstracts an intact VAD span as LongSpan, StrongThenQuiet or
TooShort. QuietCanCheck and TooShortCannotCheck check the transition into
Mac verification. C tests exercise the actual 28-frame boundary, minimum
sample count, onset changes, reference loss and expiry.
Send can succeed, expire or find the sender busy. NoRequeue prevents a
second send for the same offer. The transport C regression covers 149999
and 150000 microseconds, disconnect and cancellation before the write.

This finite model does not validate acoustic echo cancellation or speaker
separation. Those require the physical reference, double-talk, quiet playback
and full-ASR-prefix checks on the S31.

The experimental residual-speech gate is covered by the actual C
`bot_audio/test_barge_gate`: attenuated speech with short gaps, echo-only input,
separated bursts and permission loss. It changes acoustic admission, not the
token/Stop transitions modelled here; rerun this twin alongside that regression.

`RetrySuffix.cfg` keeps the physical 2026-12-05 counterexample: a lost-prefix
barge is rejected, but a fresh retry token/AFE reset reclassifies the ongoing
sentence's suffix as a new input. The corrected model preserves quarantine
through retry; only newly observed quiet permits a fresh onset. Production
`incomplete_input.h` additionally requires 300 ms of valid quiet samples with
both raw energy and VAD quiet, rejects reset/stall gaps, and gates actual PCM
buffering/delivery/readiness. This detects acoustic boundaries; it does not
prove sentence semantics or replace reviewing the actual ASR text.
