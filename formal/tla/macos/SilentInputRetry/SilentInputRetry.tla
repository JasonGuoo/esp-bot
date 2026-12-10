-------------------- MODULE SilentInputRetry --------------------
EXTENDS Naturals
CONSTANT SilentFailure
VARIABLES phase, failures, token, pending, ttsJobs
vars == <<phase, failures, token, pending, ttsJobs>>
Init == /\ phase = "Listening" /\ failures = 0 /\ token = 1 /\ pending = 0 /\ ttsJobs = 0
Begin == /\ phase = "Listening" /\ pending = 0 /\ phase' = "Processing" /\ pending' = token
         /\ UNCHANGED <<failures, token, ttsJobs>>
Empty == /\ phase = "Processing" /\ pending = token
         /\ failures' = failures + 1 /\ phase' = (IF failures = 0 THEN "Listening" ELSE "Idle")
         /\ ttsJobs' = (IF SilentFailure THEN 0 ELSE 1) /\ pending' = 0 /\ UNCHANGED token
Valid == /\ phase = "Processing" /\ pending = token
         /\ failures' = 0 /\ phase' = "Listening" /\ pending' = 0 /\ UNCHANGED <<token,ttsJobs>>
Stop == /\ phase # "Idle" /\ token < 4 /\ token' = token + 1 /\ phase' = "Idle"
        /\ UNCHANGED <<failures,pending,ttsJobs>>
Wake == /\ phase = "Idle" /\ token < 4 /\ token' = token + 1
        /\ phase' = "Listening" /\ failures' = 0 /\ UNCHANGED <<pending,ttsJobs>>
Late == /\ pending # 0 /\ pending # token /\ pending' = 0
        /\ UNCHANGED <<phase,failures,token,ttsJobs>>
Next == Begin \/ Empty \/ Valid \/ Stop \/ Wake \/ Late \/ UNCHANGED vars
Spec == Init /\ [][Next]_vars
NoFailureSpeech == ttsJobs = 0
BoundedRetry == failures \in 0..2
NoRetryAfterExhaustion == failures = 2 => phase = "Idle"
==============================================================
