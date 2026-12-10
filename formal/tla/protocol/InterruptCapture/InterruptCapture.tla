-------------------- MODULE InterruptCapture --------------------
EXTENDS Naturals, Sequences
CONSTANT PreservePrefix, CaptureBeforeSettled, PreserveRetryGuard
VARIABLES phase, token, source, future, ring, delivered, revoked, prefixLost, referenceSettled, wholeExpected, retryGuard
vars == <<phase,token,source,future,ring,delivered,revoked,prefixLost,referenceSettled,wholeExpected,retryGuard>>
Init == /\ phase = "Speaking" /\ token = 1 /\ source = 1 /\ future = 2
        /\ ring = <<>> /\ delivered = <<>> /\ revoked = FALSE /\ prefixLost = FALSE /\ referenceSettled = FALSE /\ wholeExpected = FALSE /\ retryGuard = FALSE
ReferenceReady == /\ ~referenceSettled /\ phase # "Stopped" /\ referenceSettled' = TRUE
                  /\ UNCHANGED <<phase,token,source,future,ring,delivered,revoked,prefixLost,wholeExpected,retryGuard>>
Onset == /\ phase = "Speaking" /\ phase' = "Detected"
         /\ wholeExpected' = TRUE
         /\ prefixLost' = (~referenceSettled /\ ~CaptureBeforeSettled)
         /\ ring' = IF prefixLost' THEN <<[owner |-> future, word |-> 2]>>
                     ELSE <<[owner |-> future, word |-> 1],[owner |-> future, word |-> 2]>>
         /\ UNCHANGED <<token,source,future,delivered,revoked,referenceSettled,retryGuard>>
ReferenceLost == /\ phase = "Detected" /\ prefixLost' = TRUE
                 /\ referenceSettled' = FALSE /\ wholeExpected' = FALSE /\ ring' = <<>>
                 /\ UNCHANGED <<phase,token,source,future,delivered,revoked,retryGuard>>
LateOnset == /\ phase = "Speaking" /\ phase' = "Detected" /\ prefixLost' = TRUE
             /\ ring' = <<[owner |-> future, word |-> 2]>>
             /\ UNCHANGED <<token,source,future,delivered,revoked,referenceSettled,wholeExpected,retryGuard>>
Adopt == /\ phase = "Detected" /\ referenceSettled /\ token' = future
         /\ retryGuard' = prefixLost
         /\ phase' = IF prefixLost THEN "Retry" ELSE "Listening"
         /\ ring' = IF prefixLost THEN <<>> ELSE IF PreservePrefix THEN ring ELSE Tail(ring)
         /\ UNCHANGED <<source,future,delivered,revoked,prefixLost,referenceSettled,wholeExpected>>
RetryReset == /\ phase = "Retry" /\ phase' = "RetryReady"
              /\ retryGuard' = (retryGuard /\ PreserveRetryGuard)
              /\ UNCHANGED <<token,source,future,ring,delivered,revoked,prefixLost,referenceSettled,wholeExpected>>
RetrySuffix == /\ phase = "RetryReady"
               /\ phase' = IF retryGuard THEN "RetryRejected" ELSE "Listening"
               /\ ring' = IF retryGuard THEN <<>> ELSE <<[owner |-> future, word |-> 2]>>
               /\ UNCHANGED <<token,source,future,delivered,revoked,prefixLost,referenceSettled,wholeExpected,retryGuard>>
\* Only fresh observed quiet samples, with both raw energy and VAD quiet,
\* discharge quarantine. Token/AFE resets and stalled time cannot do this.
ObservedQuiet == /\ phase \in {"RetryReady", "RetryRejected"} /\ retryGuard
                 /\ phase' = "RetryQuiet" /\ retryGuard' = FALSE
                 /\ UNCHANGED <<token,source,future,ring,delivered,revoked,prefixLost,referenceSettled,wholeExpected>>
FreshRetry == /\ phase = "RetryQuiet" /\ phase' = "Listening"
              /\ ring' = <<[owner |-> future, word |-> 1]>>
              /\ UNCHANGED <<token,source,future,delivered,revoked,prefixLost,referenceSettled,wholeExpected,retryGuard>>
Deliver == /\ phase = "Listening" /\ ~revoked /\ Len(ring)>0
           /\ delivered' = Append(delivered,Head(ring)) /\ ring' = Tail(ring)
           /\ UNCHANGED <<phase,token,source,future,revoked,prefixLost,referenceSettled,wholeExpected,retryGuard>>
Stop == /\ ~revoked /\ revoked' = TRUE /\ phase' = "Stopped" /\ ring' = <<>>
        /\ token' = 3 /\ UNCHANGED <<source,future,delivered,prefixLost,referenceSettled,wholeExpected,retryGuard>>
OldReceipt == UNCHANGED vars
Next == RetryReset \/ RetrySuffix \/ ObservedQuiet \/ FreshRetry \/ ReferenceReady \/ ReferenceLost \/ Onset \/ LateOnset \/ Adopt \/ Deliver \/ Stop \/ OldReceipt
Spec == Init /\ [][Next]_vars
EarlyOnsetKept == phase="Detected" /\ wholeExpected => ~prefixLost
WholePrefix == Len(delivered)>0 => delivered[1].word=1
BornWithFutureToken == \A i \in 1..Len(ring): ring[i].owner=future
DeliveredUnderAdoption == phase="Listening" => token=future
StoppedCannotReplay == revoked => ring = <<>>
NoPostStopDelivery == [][revoked => UNCHANGED delivered]_vars
=================================================================
