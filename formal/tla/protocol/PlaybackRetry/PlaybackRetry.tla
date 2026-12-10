-------------------- MODULE PlaybackRetry --------------------
EXTENDS Naturals, Sequences, TLC
CONSTANT LatchAbnormal
VARIABLES abnormal, receipt, followup, pending, stage, queue, oldActive, busy
vars == <<abnormal,receipt,followup,pending,stage,queue,oldActive,busy>>
Init == /\ abnormal \in BOOLEAN /\ receipt = FALSE /\ followup = FALSE
        /\ pending = FALSE /\ stage = "Old" /\ queue = <<>>
        /\ oldActive = TRUE /\ busy = FALSE
Terminal == /\ ~receipt /\ stage = "Old" /\ receipt' = TRUE
            /\ pending' = (LatchAbnormal /\ abnormal)
            /\ oldActive' = abnormal
            /\ UNCHANGED <<abnormal,followup,stage,queue,busy>>
\* Prefix failure can prepare a retry before or after the hardware receipt.
Retry == /\ ~followup /\ stage = "Old" /\ followup' = TRUE
         /\ UNCHANGED <<abnormal,receipt,pending,stage,queue,oldActive,busy>>
Handoff == /\ receipt /\ followup /\ stage = "Old"
           /\ queue' = IF pending THEN <<"Cancel", "Begin">> ELSE <<"Begin">>
           /\ pending' = FALSE /\ stage' = "New"
           /\ UNCHANGED <<abnormal,receipt,followup,oldActive,busy>>
\* Authenticated control messages use the same ordered WebSocket.
Receive == /\ Len(queue)>0 /\ queue'=Tail(queue)
           /\ oldActive'= IF Head(queue)="Cancel" THEN FALSE ELSE oldActive
           /\ busy'= (busy \/ (Head(queue)="Begin" /\ oldActive))
           /\ UNCHANGED <<abnormal,receipt,followup,pending,stage>>
Stop == /\ stage="Old" /\ stage'="Stopped" /\ queue' = <<"Cancel">>
        /\ UNCHANGED <<abnormal,receipt,followup,pending,oldActive,busy>>
\* A stale DONE or failed send cannot discharge cancellation. Retrying the
\* control send is represented by stuttering before successful Handoff.
StaleOrSendFailure == UNCHANGED vars
Next == Terminal \/ Retry \/ Handoff \/ Receive \/ Stop \/ StaleOrSendFailure
Spec == Init /\ [][Next]_vars
NoBusyRetry == ~busy
NoBeginAfterStop == stage="Stopped" => ~("Begin" \in {queue[i]:i \in 1..Len(queue)})
==============================================================
