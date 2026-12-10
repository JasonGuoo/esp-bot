------------------------------ MODULE RouteRace ------------------------------
(* First-token-wins route racing in server/xiaodai-core/src/core.rs (`plan`/`drive`).
   Routes are tried in configured order. With RaceAtStart every route starts at t0;
   otherwise route k+1 starts when the first-token timer fires or at once when every
   started route has failed. The first route to produce visible text wins and every
   other started route is cancelled. A failure after the first token ends the turn
   with an error (no failover mid-answer; the brain escalates). A route may hang
   forever: FirstToken/Fail have no fairness, only the turn timeout and the
   failover timer are fair. *)
EXTENDS Naturals, FiniteSets
CONSTANTS N, RaceAtStart, CancelLosers

Routes == 1..N
VARIABLES status, winner, result
vars == <<status, winner, result>>

Statuses == {"idle", "pending", "streaming", "failed", "cancelled", "done"}
None == 0
TypeOK == /\ status \in [Routes -> Statuses]
          /\ winner \in 0..N
          /\ result \in {"none", "done", "error", "cancelled", "timeout"}

Started == {r \in Routes : status[r] # "idle"}
Live == {r \in Routes : status[r] \in {"pending", "streaming"}}
NextRoute == IF \E r \in Routes : status[r] = "idle"
             THEN CHOOSE r \in Routes : status[r] = "idle" /\ \A q \in 1..(r-1) : status[q] # "idle"
             ELSE None

Init == /\ status = [r \in Routes |-> IF RaceAtStart \/ r = 1 THEN "pending" ELSE "idle"]
        /\ winner = None /\ result = "none"

\* Stops every live attempt (the core drops the HTTP stream / interrupts Luna).
StopAll(s) == [r \in Routes |-> IF s[r] \in {"pending", "streaming"} THEN "cancelled" ELSE s[r]]

\* Staggered plan: first-token timer for the next stage.
TimerFires == /\ result = "none" /\ winner = None /\ NextRoute # None
              /\ status' = [status EXCEPT ![NextRoute] = "pending"]
              /\ UNCHANGED <<winner, result>>

FirstToken(r) == /\ result = "none" /\ winner = None /\ status[r] = "pending"
                 /\ winner' = r
                 /\ status' = [q \in Routes |-> IF q = r THEN "streaming"
                                ELSE IF CancelLosers /\ status[q] = "pending" THEN "cancelled"
                                ELSE status[q]]
                 /\ UNCHANGED result

\* Failure before the first token: the next stage starts at once (core.rs "Immediate
\* failover on error"), or the turn errors once every route has been tried and failed.
FailEarly(r) == /\ result = "none" /\ status[r] = "pending"
                /\ LET failed == [status EXCEPT ![r] = "failed"]
                       allFailed == \A q \in Routes : failed[q] \in {"failed", "cancelled"}
                       nxt == NextRoute
                   IN IF winner = None /\ nxt # None
                      THEN status' = [failed EXCEPT ![nxt] = "pending"] /\ UNCHANGED <<winner, result>>
                      ELSE /\ status' = failed
                           /\ result' = IF winner = None /\ allFailed THEN "error" ELSE result
                           /\ UNCHANGED winner

\* The winner's stream breaks after it has spoken: the turn ends with an error.
FailWinner == /\ result = "none" /\ winner # None /\ status[winner] = "streaming"
              /\ result' = "error"
              /\ status' = StopAll([status EXCEPT ![winner] = "failed"])
              /\ UNCHANGED winner

Finish == /\ result = "none" /\ winner # None /\ status[winner] = "streaming"
          /\ result' = "done"
          /\ status' = IF CancelLosers THEN StopAll([status EXCEPT ![winner] = "done"])
                       ELSE [status EXCEPT ![winner] = "done"]
          /\ UNCHANGED winner

UserCancel == /\ result = "none" /\ result' = "cancelled" /\ status' = StopAll(status)
              /\ UNCHANGED winner
TurnTimeout == /\ result = "none" /\ result' = "timeout" /\ status' = StopAll(status)
               /\ UNCHANGED winner

Next == \/ TimerFires \/ FailWinner \/ Finish \/ UserCancel \/ TurnTimeout
        \/ \E r \in Routes : FirstToken(r) \/ FailEarly(r)

Spec == Init /\ [][Next]_vars /\ WF_vars(TurnTimeout)

\* Safety
AtMostOneSpeaker == Cardinality({r \in Routes : status[r] \in {"streaming", "done"}}) <= 1
WinnerIsTheSpeaker == winner # None => status[winner] \in {"streaming", "done", "failed", "cancelled"}
DoneHasWinner == result = "done" => winner # None /\ status[winner] = "done"
\* No attempt keeps running (and billing / holding a socket) after the turn has ended.
NoLeakAfterEnd == result # "none" => Live = {}
\* An error without any answer means every route was actually tried.
ErrorTriedEverything == (result = "error" /\ winner = None) => Started = Routes
\* Liveness: every turn ends.
Terminates == <>(result # "none")
=============================================================================
