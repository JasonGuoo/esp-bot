--------------------------- MODULE ResponsiveDelivery ---------------------------
EXTENDS Naturals, FiniteSets
CONSTANT WideSettle, WaitForJob, AcceptStale
VARIABLES version, pending, settled, jobs, running, said
vars == <<version, pending, settled, jobs, running, said>>
Init ==
    /\ version = 1 /\ pending = 0 /\ settled = {}
    /\ jobs = {1,2} /\ running = TRUE /\ said = 0
\* Two heard summaries, only A belongs to this conversation. A worker may
\* remain stuck forever. Its return must not reopen output after Stop.
Start ==
    /\ running /\ pending = 0 /\ pending' = version
    /\ UNCHANGED <<version,settled,jobs,running,said>>
Stop ==
    /\ running /\ (~WaitForJob \/ pending = 0)
    /\ running' = FALSE /\ version' = version + 1 /\ said' = 0
    /\ UNCHANGED <<pending,settled,jobs>>
Restart ==
    /\ ~running /\ version <= 2 /\ running' = TRUE
    /\ UNCHANGED <<version,pending,settled,jobs,said>>
Return ==
    /\ pending # 0 /\ pending' = 0
    /\ said' = IF running /\ (AcceptStale \/ pending = version) THEN pending ELSE said
    /\ UNCHANGED <<version,settled,jobs,running>>
Decline ==
    /\ running /\ pending = 0 /\ settled = {}
    /\ settled' = IF WideSettle THEN {"A","B"} ELSE {"A"}
    /\ UNCHANGED <<version,pending,jobs,running,said>>
CancelOne ==
    /\ 1 \in jobs /\ jobs' = jobs \ {1}
    /\ UNCHANGED <<version,pending,settled,running,said>>
Next == Start \/ Stop \/ Restart \/ Return \/ Decline \/ CancelOne
Spec == Init /\ [][Next]_vars
StopAvailable == running => ENABLED Stop
SpeechCurrent == said = 0 \/ (running /\ said = version)
OnlyAddressed == "B" \notin settled
OtherTaskSurvives == 2 \in jobs
NoLateSpeech == [][~running => UNCHANGED said]_vars
=============================================================================
