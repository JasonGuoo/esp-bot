-------------------- MODULE KeywordWindow --------------------
EXTENDS Naturals, Sequences
CONSTANT KeepOnset
VARIABLES phase, frames, window, asleep, allowed
vars == <<phase,frames,window,asleep,allowed>>
Init == /\ phase = "Quiet" /\ frames = <<>> /\ window = 0
        /\ asleep \in BOOLEAN /\ allowed = TRUE
Sleep == /\ asleep' = ~asleep /\ UNCHANGED <<phase,frames,window,allowed>>
Quiet == /\ phase = "Quiet" /\ UNCHANGED vars
Start == /\ phase = "Quiet" /\ allowed
         /\ phase' = "Speech"
         /\ frames' = IF KeepOnset THEN <<1,2,3>> ELSE <<3>>
         /\ window' = 1 /\ UNCHANGED <<asleep,allowed>>
Continue == /\ phase = "Speech" /\ window < 3 /\ allowed
            /\ frames' = Append(frames,window+3) /\ window' = window+1
            /\ UNCHANGED <<phase,asleep,allowed>>
Silence == /\ phase = "Speech" /\ phase' = "Quiet"
           /\ frames' = <<>> /\ window' = 0 /\ UNCHANGED <<asleep,allowed>>
Close == /\ allowed /\ allowed' = FALSE /\ phase' = "Quiet"
         /\ frames' = <<>> /\ window' = 0 /\ UNCHANGED asleep
Open == /\ ~allowed /\ allowed' = TRUE /\ UNCHANGED <<phase,frames,window,asleep>>
Next == Sleep \/ Quiet \/ Start \/ Continue \/ Silence \/ Close \/ Open
Spec == Init /\ [][Next]_vars
OnsetPreserved == phase = "Speech" => frames = SubSeq(<<1,2,3,4,5>>,1,window+2)
QuietDoesNotSpendWindow == phase = "Quiet" => window = 0 /\ frames = <<>>
ClosedHasNoHistory == ~allowed => frames = <<>>
SleepDoesNotChangeInput == [][(asleep' # asleep) => UNCHANGED <<phase,frames,window,allowed>>]_vars
===============================================================
