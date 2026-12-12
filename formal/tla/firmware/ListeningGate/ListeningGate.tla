-------------------------- MODULE ListeningGate --------------------------
EXTENDS Naturals
CONSTANTS MaxTokens, RequiredBlocks, QuietLimit, IgnoreSparseNoise
ASSUME MaxTokens \in Nat \ {0}
VARIABLES phase, issued, owner, capture, roomEvent, needsEnergy, blocks, quiet
vars == <<phase, issued, owner, capture, roomEvent, needsEnergy, blocks, quiet>>

Init == /\ phase = "Idle" /\ issued = 0 /\ owner = 0 /\ capture = 0
        /\ roomEvent = FALSE /\ needsEnergy = FALSE /\ blocks = 0 /\ quiet = 0

\* Face, gaze and ambient sound can update passive behaviour.
Observe == /\ roomEvent' = ~roomEvent
           /\ UNCHANGED <<phase, issued, owner, capture, needsEnergy, blocks, quiet>>

Wake(spoken) == /\ phase \in {"Idle", "Reminder"} /\ issued < MaxTokens
        /\ issued' = issued + 1 /\ owner' = issued'
        /\ needsEnergy' = TRUE /\ blocks' = 0 /\ quiet' = 0
        /\ (IF spoken THEN phase' \in {"WakeAck", "Listening"} ELSE phase' = "Listening")
        /\ UNCHANGED <<capture, roomEvent>>

Remind == /\ phase = "Idle" /\ phase' = "Reminder"
          /\ UNCHANGED <<issued, owner, capture, roomEvent, needsEnergy, blocks, quiet>>

EndLine == /\ phase \in {"WakeAck", "Reminder"}
           /\ phase' = IF phase = "WakeAck" THEN "Listening" ELSE "Idle"
           /\ UNCHANGED <<issued, owner, capture, roomEvent, needsEnergy, blocks, quiet>>

\* A VAD onset carries the capture token it was observed under.
Onset(t) == /\ t \in 1..issued
            /\ (IF phase = "Listening" /\ t = owner /\ (~needsEnergy \/ blocks = RequiredBlocks)
                THEN /\ phase' = "Recording" /\ capture' = t
                ELSE UNCHANGED <<phase, capture>>)
            /\ UNCHANGED <<issued, owner, roomEvent, needsEnergy, blocks, quiet>>

\* Abstract the rolling window and AFE hold. Expiry may discard some
\* or all evidence. The C regression checks the exact microsecond bounds.
Energy == /\ phase = "Listening"
          /\ blocks < RequiredBlocks /\ blocks' = blocks + 1
          /\ UNCHANGED <<phase, issued, owner, capture, roomEvent, needsEnergy, quiet>>
Expire == /\ phase = "Listening" /\ blocks > 0 /\ blocks' \in 0..(blocks - 1)
          /\ UNCHANGED <<phase, issued, owner, capture, roomEvent, needsEnergy, quiet>>

\* Two 480 ms steps abstract a full 960 ms window. Sparse means the
\* total and suffix votes still pass, with no current syllable. Soft
\* models sustained activity that invalidates the quiet-window vote.
Window(sparse) == /\ phase = "Recording"
                  /\ quiet' = IF sparse /\ ~IgnoreSparseNoise THEN 0 ELSE quiet + 1
                  /\ phase' = IF quiet' >= QuietLimit THEN "Draining" ELSE "Recording"
                  /\ UNCHANGED <<issued, owner, capture, roomEvent, needsEnergy, blocks>>
Quiet == Window(FALSE) \/ Window(TRUE)
Soft == /\ phase = "Recording" /\ quiet' = 0
        /\ UNCHANGED <<phase, issued, owner, capture, roomEvent, needsEnergy, blocks>>
VadEnd == /\ phase = "Recording" /\ phase' = "Draining"
          /\ UNCHANGED <<issued, owner, capture, roomEvent, needsEnergy, blocks, quiet>>
\* UtteranceCommit checks resumption during drain and the wire protocol.
Submit == /\ phase = "Draining" /\ phase' = "Submitted" /\ capture' = 0
          /\ UNCHANGED <<issued, owner, roomEvent, needsEnergy, blocks, quiet>>

Stop == /\ phase # "Idle" /\ phase' = "Idle" /\ owner' = 0 /\ capture' = 0
        /\ needsEnergy' = FALSE /\ blocks' = 0 /\ quiet' = 0 /\ UNCHANGED <<issued, roomEvent>>

Next == Observe \/ Wake(TRUE) \/ Wake(FALSE) \/ Remind \/ EndLine \/ Quiet \/ Soft \/ VadEnd \/ Submit \/ Stop
        \/ Energy \/ Expire \/ (\E t \in 1..issued : Onset(t))
Spec == Init /\ [][Next]_vars /\ WF_vars(EndLine)

QuietReleases == phase = "Recording" => quiet < 2
SparseProgress == [][Window(TRUE) => quiet' > quiet]_vars
SoftResets == [][Soft => (quiet' = 0 /\ phase' = "Recording")]_vars
ShortPauseSafe == [][(Quiet /\ quiet = 0) => phase' = "Recording"]_vars
ManualAndSpokenGuarded == phase = "Listening" => needsEnergy
NoImpulseStart == phase = "Recording" => blocks >= 6
OnlyIntentAuthorizes == (owner # 0) = (phase \in {"WakeAck","Listening","Recording","Draining","Submitted"})
OnlyFreshInput == /\ (capture # 0) = (phase \in {"Recording","Draining"})
                  /\ (phase = "Recording" => capture = owner /\ owner = issued)
RoomDoesNotWake == [][(roomEvent' # roomEvent) => UNCHANGED <<phase, owner, capture>>]_vars
WeakOnsetKeepsWake ==
    [][(phase = "Listening" /\ needsEnergy /\ blocks < RequiredBlocks /\ Onset(owner))
       => UNCHANGED <<phase, owner, capture>>]_vars
LineEventuallyEnds == (phase = "WakeAck" ~> phase # "WakeAck") /\
                      (phase = "Reminder" ~> phase # "Reminder")
=============================================================================
