------------------------ MODULE UtteranceCommit ------------------------
EXTENDS Naturals
CONSTANTS MaxFrames, QueueFrames
ASSUME MaxFrames \in Nat \ {0}
VARIABLES phase, sent, received, pauseWire, pauseAt, attempted, candidate, transcript, guard
vars == <<phase, sent, received, pauseWire, pauseAt, attempted, candidate, transcript, guard>>

CaptureInit == /\ phase = "Speaking" /\ sent = 0 /\ received = 0
        /\ pauseWire = 0 /\ pauseAt = 0 /\ attempted = FALSE /\ candidate = 0 /\ transcript = 0 /\ guard = "Open"

\* Before this turn, the authorized 800 ms prefix can be released
\* alongside 5200 ms of live input for a partial TCP record. Count 10 ms
\* frames in batches of ten. No ASR or commit while this backlog drains.
VARIABLES queued, elapsed
Init == /\ CaptureInit /\ queued = 80 /\ elapsed = FALSE
Stall == /\ queued >= 80 /\ queued < 600 /\ queued' = queued + 10
         /\ UNCHANGED vars
Resume == /\ queued \in {300,600} /\ queued' = 0 /\ UNCHANGED vars
StallStop == /\ queued > 0 /\ queued' = 0 /\ phase' = "Stopped"
             /\ UNCHANGED <<sent, received, pauseWire, pauseAt, attempted, candidate, transcript, guard>>
QueueFits == queued <= QueueFrames
StallCancellable == queued > 0 => ENABLED StallStop

Speak == /\ phase \in {"Speaking","Draining"} /\ sent < MaxFrames
         /\ sent' = sent+1 /\ phase' = "Speaking"
         /\ UNCHANGED <<received, pauseWire, pauseAt, attempted, candidate, transcript, guard>>

\* Same-token raw energy can only veto sealing. Without confirmed
\* speech, a finite guard expires even in sustained noise.
Energy == /\ phase = "Draining" /\ guard = "Open" /\ guard' = "Holding"
          /\ UNCHANGED <<phase, sent, received, pauseWire, pauseAt, attempted, candidate, transcript>>
Expire == /\ phase = "Draining" /\ guard = "Holding" /\ guard' = "Expired"
          /\ UNCHANGED <<phase, sent, received, pauseWire, pauseAt, attempted, candidate, transcript>>

Pause == /\ phase = "Speaking" /\ sent > 0 /\ phase' = "Draining"
         /\ pauseWire' = IF pauseWire = 0 THEN sent ELSE pauseWire
         /\ guard' = "Open"
        /\ UNCHANGED <<sent, received, pauseAt, attempted, candidate, transcript>>

\* One WSS pause per capture. Its last PCM frame might still be in transit.
ReceivePause == /\ phase \in {"Speaking","Draining","CommitSent"}
                /\ pauseWire > 0 /\ pauseWire >= received /\ pauseAt = 0 /\ ~attempted
                /\ pauseAt' = pauseWire
                /\ UNCHANGED <<phase, sent, received, pauseWire, attempted, candidate, transcript, guard>>

ReceiveFrame == /\ phase \in {"Speaking","Draining","CommitSent"} /\ received < sent
                /\ received' = received+1
                /\ candidate' = IF received' > pauseAt THEN 0 ELSE candidate
                /\ pauseAt' = IF received' > pauseAt THEN 0 ELSE pauseAt
                /\ UNCHANGED <<phase, sent, pauseWire, attempted, transcript, guard>>

TryASR == /\ phase \in {"Speaking","Draining","CommitSent"} /\ ~attempted
          /\ pauseAt = received /\ received > 0 /\ attempted' = TRUE
          /\ candidate' \in {0, received}  \* busy or successful
          /\ UNCHANGED <<phase, sent, received, pauseWire, pauseAt, transcript, guard>>

SendCommit == /\ phase = "Draining" /\ guard # "Holding" /\ phase' = "CommitSent"
              /\ UNCHANGED <<sent, received, pauseWire, pauseAt, attempted, candidate, transcript, guard>>

Admit == /\ phase = "CommitSent" /\ received = sent
         /\ transcript' = IF candidate # 0 THEN candidate ELSE received
         /\ phase' = "Admitted"
         /\ UNCHANGED <<sent, received, pauseWire, pauseAt, attempted, candidate, guard>>

Stop == /\ phase \in {"Speaking","Draining","CommitSent"} /\ phase' = "Stopped" /\ candidate' = 0
        /\ UNCHANGED <<sent, received, pauseWire, pauseAt, attempted, transcript, guard>>
Terminal == phase \in {"Stopped","Admitted"} /\ UNCHANGED vars
\* The END clock advances even when the sender is not scheduled.
\* A newer pause restarts it. A sender poll (stutter) never does.
WaitEnd == /\ phase = "Draining" /\ ~elapsed /\ elapsed' = TRUE /\ UNCHANGED vars
CaptureNext == \/ (Pause /\ elapsed' = FALSE)
               \/ WaitEnd
               \/ ((Energy \/ Expire \/ Speak \/ ReceivePause \/ ReceiveFrame \/ TryASR \/
                    (elapsed /\ SendCommit) \/ Admit \/ Stop \/ Terminal) /\ UNCHANGED elapsed)
Next == ((Stall \/ Resume \/ StallStop) /\ UNCHANGED elapsed) \/ (queued = 0 /\ CaptureNext /\ UNCHANGED queued)
allVars == <<vars, queued, elapsed>>
Spec == Init /\ [][Next]_allVars /\ WF_queued(Stall) /\ WF_queued(Resume) /\ WF_elapsed(WaitEnd)
        /\ WF_vars(Expire) /\ WF_vars(ReceiveFrame) /\ WF_vars(Admit)

NoSecondWait == phase = "Draining" /\ elapsed /\ guard # "Holding" => ENABLED (Next /\ phase' = "CommitSent")
NoEarlySeal == [][(phase = "Draining" /\ ~elapsed) => phase' # "CommitSent"]_allVars

CannotSealOverOnset == [][(phase = "Draining" /\ guard = "Holding") => phase' # "CommitSent"]_vars
HoldEnds == (phase = "Draining" /\ guard = "Holding") ~> (phase # "Draining" \/ guard # "Holding")
FreshPrefix == candidate = 0 \/ candidate = received
CompleteUtterance == (transcript > 0) = (phase = "Admitted") /\
                     (phase = "Admitted" => transcript = sent /\ received = sent)
CommitBeforeAnswer == [][(phase' = "Admitted" /\ phase # "Admitted") => phase = "CommitSent"]_vars
DrainsAfterCommit == phase = "CommitSent" ~> phase \in {"Admitted","Stopped"}
=============================================================================
