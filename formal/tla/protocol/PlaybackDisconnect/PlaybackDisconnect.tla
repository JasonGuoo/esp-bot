---------------- MODULE PlaybackDisconnect ----------------
EXTENDS Naturals, TLC
CONSTANTS ObserveQueuedClose, LeadFrames
VARIABLE primed
VARIABLES turn, phase, closed, failed, ready, notice, lease, receipt, stopped
vars == <<turn,phase,closed,failed,ready,notice,lease,receipt,stopped>>
Init == /\ turn=1 /\ phase="Prepared" /\ closed=FALSE /\ failed=FALSE
        /\ primed=0
        /\ ready=FALSE /\ notice=0 /\ lease=TRUE /\ receipt=FALSE /\ stopped=FALSE
Ready == /\ lease /\ ~failed /\ ~ready /\ ready'=TRUE
         /\ UNCHANGED <<turn,phase,closed,failed,notice,lease,receipt,stopped>>
QueueLast == /\ lease /\ ready /\ ~closed /\ phase="Prepared" /\ phase'="Queued"
             /\ UNCHANGED <<turn,closed,failed,ready,notice,lease,receipt,stopped>>
WriteEnd == /\ lease /\ phase="Queued" /\ ~closed /\ phase'="Written"
            /\ UNCHANGED <<turn,closed,failed,ready,notice,lease,receipt,stopped>>
Close == /\ lease /\ ~closed /\ closed'=TRUE
         /\ UNCHANGED <<turn,phase,failed,ready,notice,lease,receipt,stopped>>
\* Worker termination stays observable even after the last output was queued.
Detect == /\ lease /\ closed /\ ~failed /\ phase#"Written"
          /\ (ObserveQueuedClose \/ phase#"Queued")
          /\ failed'=TRUE /\ ready'=FALSE /\ notice'=notice+1
          /\ UNCHANGED <<turn,phase,closed,lease,receipt,stopped>>
\* This is an actual current hardware terminal receipt, never TCP completion.
Terminal == /\ lease /\ (failed \/ phase="Written")
            /\ lease'=FALSE /\ receipt'=TRUE
            /\ UNCHANGED <<turn,phase,closed,failed,ready,notice,stopped>>
Stop == /\ lease /\ lease'=FALSE /\ stopped'=TRUE
        /\ UNCHANGED <<turn,phase,closed,failed,ready,notice,receipt>>
NewTurn == /\ ~lease /\ turn=1 /\ turn'=2 /\ phase'="Prepared"
           /\ closed'=FALSE /\ failed'=FALSE /\ ready'=FALSE /\ notice'=0
           /\ lease'=TRUE /\ receipt'=FALSE /\ stopped'=FALSE
\* The gateway drops old transport futures on replacement; old ready/receipt
\* messages fail the current token+stream check rather than mutating the lease.
StaleOrDuplicate == UNCHANGED vars
\* One successful non-final enqueue per select. A full channel is a
\* stutter. After the lead, normal paced frames are also abstracted away.
Prime == /\ lease /\ ready /\ ~closed /\ phase="Prepared"
         /\ primed < LeadFrames /\ primed'=primed+1 /\ UNCHANGED vars
\* A scheduling delay consumes at most one queue of credit. Refill uses
\* the same one-frame, interruptible Prime and cannot bypass a full queue.
Drain == /\ lease /\ ready /\ ~closed /\ phase="Prepared"
         /\ primed > 0 /\ primed' \in 0..(primed-1) /\ UNCHANGED vars
Next == \/ Prime
        \/ Drain
        \/ (NewTurn /\ primed'=0)
        \/ ((Ready \/ QueueLast \/ WriteEnd \/ Close \/ Detect \/ Terminal \/ Stop \/ StaleOrDuplicate)
            /\ UNCHANGED primed)
allVars == <<vars,primed>>
Spec == Init /\ [][Next]_allVars /\ WF_vars(Detect)
BoundedLead == primed <= 12 /\ (primed > 0 => ready \/ failed)
CanStopDuringLead == (lease /\ primed > 0) => ENABLED (Stop /\ UNCHANGED primed)
NoFalseDisconnect == phase="Written" => ~failed
OneNotification == notice<=1
NoRearm == failed => ~ready
LeaseNeedsReceiptOrStop == ~lease => receipt \/ stopped
DisconnectNotForgotten == \A t \in 1..2 :
    (turn=t /\ lease /\ closed /\ phase#"Written") ~> (turn#t \/ ~lease \/ failed)
============================================================
