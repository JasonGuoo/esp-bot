---------------------------- MODULE PlaybackWait ----------------------------
EXTENDS Naturals
CONSTANT FirstLimit
VARIABLES remote, started, age, phase
vars == <<remote, started, age, phase>>
\* age counts half seconds without PCM. Tick denotes one more interval
\* without input. Frame at 5 ticks abstracts the observed 2372 ms + transit.
Init == /\ remote \in BOOLEAN /\ started = FALSE /\ age = 0 /\ phase = "Active"
Limit == IF remote /\ ~started THEN FirstLimit ELSE 4
Tick == /\ phase = "Active"
        /\ age' = age + 1
        /\ phase' = IF age' > Limit THEN "Failed" ELSE "Active"
        /\ UNCHANGED <<remote,started>>
Frame == /\ phase = "Active"
         /\ started' = TRUE /\ age' = 0
         /\ UNCHANGED <<remote,phase>>
Stop == /\ phase = "Active" /\ phase' = "Cancelled"
        /\ UNCHANGED <<remote,started,age>>
Next == Tick \/ Frame \/ Stop \/ (phase # "Active" /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Tick)
TolerateReadyDelay == (remote /\ ~started /\ age <= 5) => phase # "Failed"
BoundedWait == phase = "Active" => age <= (IF remote /\ ~started THEN 6 ELSE 4)
StopIsFinal == [](phase = "Cancelled" => [] (phase = "Cancelled"))
NoInfiniteSilence == (phase = "Active") ~> (started \/ phase # "Active")
=============================================================================
