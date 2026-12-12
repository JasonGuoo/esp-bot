------------------------- MODULE LiveDialogue -------------------------
EXTENDS Naturals, Sequences
CONSTANT TrustGeneration, KeepOnClose, AcceptLatePrime
VARIABLES epoch, next, pending, confirmed, history, primer, owner
vars == <<epoch,next,pending,confirmed,history,primer,owner>>
\* One row represents a cumulative confirmed prefix. Two entries suffice
\* to exercise eviction and a late receipt from an old scope.
Row == <<epoch,next>>
Push(h,r) == Append(IF Len(h)=2 THEN Tail(h) ELSE h,r)
Init == /\ epoch=1 /\ next=1 /\ pending= <<>>
        /\ primer="none" /\ owner="empty"
        /\ confirmed={} /\ history= <<>>
Generate == /\ pending= <<>> /\ next<=3 /\ owner # "stopped"
            /\ owner'="user" /\ UNCHANGED primer
            /\ pending'=Row
            /\ history'=IF TrustGeneration THEN Push(history,Row) ELSE history
            /\ next'=next+1 /\ UNCHANGED <<epoch,confirmed>>
Receipt == /\ pending # <<>>
           /\ pending'= <<>>
           /\ IF pending[1]=epoch
              THEN /\ confirmed'=confirmed \cup {pending}
                   /\ history'=Push(history,pending)
              ELSE UNCHANGED <<confirmed,history>>
           /\ UNCHANGED <<epoch,next,primer,owner>>
Discard == /\ pending # <<>> /\ pending'= <<>>
           /\ UNCHANGED <<epoch,next,confirmed,history,primer,owner>>
Reset == /\ epoch=1 /\ epoch'=2 /\ next'=1
         /\ owner'="empty" /\ primer'=IF owner="user" THEN "pending" ELSE "none"
         /\ history'=IF KeepOnClose THEN history ELSE <<>>
         /\ UNCHANGED <<pending,confirmed>>
\* An in-flight idle request may finish after cancellation.
Prime == /\ primer="pending" /\ primer'="done"
         /\ owner'=IF owner="empty" \/ AcceptLatePrime THEN "warm" ELSE owner
         /\ UNCHANGED <<epoch,next,pending,confirmed,history>>
Stop == /\ epoch=2 /\ owner # "stopped"
        /\ owner'="stopped" /\ pending'= <<>> /\ history'= <<>>
        /\ UNCHANGED <<epoch,next,confirmed,primer>>
Next == Generate \/ Receipt \/ Discard \/ Reset \/ Prime \/ Stop
Spec == Init /\ [][Next]_vars
PrimeFenced == owner="warm" => next=1
NoWait == (primer="pending" /\ pending= <<>> /\ next<=3 /\ owner # "stopped") => ENABLED Generate
StayStopped == [][owner="stopped" => owner'="stopped"]_vars
OnlyPlayed == \A i \in 1..Len(history): history[i] \in confirmed
Scope == \A i \in 1..Len(history): history[i][1]=epoch
Bounded == Len(history)<=2
Ordered == Len(history)=2 => history[1][2]<history[2][2]
=======================================================================
