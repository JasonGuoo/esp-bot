------------------------------ MODULE ReplyTiming ------------------------------
EXTENDS Naturals, Sequences
CONSTANT GuardAck
VARIABLES preload, phase, identity, eligible, ackClass, slow, ackUsed, ready, spoken, output
vars == <<preload, phase, identity, eligible, ackClass, slow, ackUsed, ready, spoken, output>>

\* Eligible abstracts negotiated voice and wake/cooldown guards. The
\* cache at the timer decision may have a short, long, unknown or missing clip. A sign-off never needs a filler.
Init == /\ preload = "Loading" /\ phase = "Idle" /\ identity = "Pending" /\ eligible \in BOOLEAN /\ ackClass \in {"Short","Long","Unknown","Missing","Signoff"}
        /\ slow = FALSE /\ ackUsed = FALSE /\ ready = {} /\ spoken = 0 /\ output = <<>>

\* An activation preempts cold model setup. A ready worker may be
\* reused. A busy worker is never required to finish before activation.
Warm == /\ phase = "Idle" /\ preload = "Loading" /\ preload' \in {"Ready","Cold"}
        /\ UNCHANGED <<phase,identity,eligible,ackClass,slow,ackUsed,ready,spoken,output>>
Activate == /\ phase = "Idle" /\ phase' = "Input"
            /\ preload' = IF preload = "Loading" THEN "Cold" ELSE preload
            /\ UNCHANGED <<identity,eligible,ackClass,slow,ackUsed,ready,spoken,output>>

Recognize == /\ phase = "Input" /\ phase' = "Thinking"
             /\ UNCHANGED <<preload, identity, eligible, ackClass, slow, ackUsed, ready, spoken, output>>

Identify == /\ identity = "Pending" /\ identity' = "Labeled"
            /\ UNCHANGED <<preload, phase, eligible, ackClass, slow, ackUsed, ready, spoken, output>>

\* The 120 ms commit deadline can pass during recognition. No speech before ASR.
Timer == /\ phase \in {"Input","Thinking"} /\ ~slow /\ slow' = TRUE
         /\ UNCHANGED <<preload, phase, identity, eligible, ackClass, ackUsed, ready, spoken, output>>

Acknowledge == /\ phase = "Thinking" /\ eligible /\ slow /\ ~ackUsed
               /\ (IF GuardAck THEN ackClass = "Short" ELSE ackClass # "Missing")
               /\ ackUsed' = TRUE /\ output' = Append(output, "Ack")
               /\ UNCHANGED <<preload, phase, identity, eligible, ackClass, slow, ready, spoken>>

FirstContent == /\ phase = "Thinking" /\ phase' = "Streaming"
                /\ UNCHANGED <<preload, identity, eligible, ackClass, slow, ackUsed, ready, spoken, output>>

\* Two TTS jobs can become ready in either order. Only the contiguous prefix is offered.
Prepare(i) == /\ phase = "Streaming" /\ i \notin ready /\ ready' = ready \cup {i}
              /\ UNCHANGED <<preload, phase, identity, eligible, ackClass, slow, ackUsed, spoken, output>>
Deliver == /\ phase = "Streaming" /\ spoken+1 \in ready
           /\ spoken' = spoken+1
           /\ output' = Append(output, IF spoken' = 1 THEN "First" ELSE "Second")
           /\ phase' = IF spoken' = 2 THEN "Done" ELSE "Streaming"
           /\ UNCHANGED <<preload, identity, eligible, ackClass, slow, ackUsed, ready>>

Stop == /\ phase \in {"Input", "Thinking", "Streaming"} /\ phase' = "Stopped"
        /\ UNCHANGED <<preload, identity, eligible, ackClass, slow, ackUsed, ready, spoken, output>>
Terminal == phase \in {"Done", "Stopped"} /\ UNCHANGED vars
Next == Warm \/ Activate \/ Recognize \/ Identify \/ Timer \/ Acknowledge \/ FirstContent
        \/ Prepare(1) \/ Prepare(2) \/ Deliver \/ Stop \/ Terminal
Spec == Init /\ [][Next]_vars /\ WF_vars(Recognize) /\ WF_vars(FirstContent)
             /\ WF_vars(Prepare(1)) /\ WF_vars(Prepare(2)) /\ WF_vars(Deliver)

ActivationNeverWaits == phase = "Idle" => ENABLED Activate
PreloadYields == phase # "Idle" => preload # "Loading"
CompatibleAck == ackUsed => ackClass = "Short"
SilentDuringASR == phase = "Input" => output = <<>>
OrderedSpeech == output \in {<<>>, <<"Ack">>, <<"First">>, <<"Ack","First">>,
                             <<"First","Second">>, <<"Ack","First","Second">>}
AckOnlyWhileWaiting == [][(~ackUsed /\ ackUsed') => (phase = "Thinking" /\ eligible /\ slow)]_vars
IdentityOnlyLabels == [][(identity # identity') => UNCHANGED <<preload, phase, spoken, output>>]_vars
SilentAfterStop == [][(phase = "Stopped") => UNCHANGED output]_vars
\* Healthy ASR, generation and TTS get service. Identity may stay pending forever.
ProgressWithoutIdentity == (phase = "Input") ~> (phase \in {"Done","Stopped"})
================================================================================
