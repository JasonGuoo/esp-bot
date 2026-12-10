------------------------------ MODULE TurnGate ------------------------------
(* turn_gate serialization in bot-server's Brain (server/bot-server/src-tauri/src/brain).
   Turns hold the read side of a fair (write-preferring) RwLock. service.reload /
   config swaps and household memory mutations first cancel the running turns, then take
   the write side and apply the new configuration. persona.reload swaps an immutable
   snapshot without the gate; every turn captures its snapshot when it starts.
   Turns may hang forever (a provider that never answers): Answer has no fairness. *)
EXTENDS Naturals, FiniteSets
CONSTANTS Turns, UseGate, CancelFirst, MaxGen

VARIABLES state, readers, swap, cfg, persona, cfgAt, perAt, ansCfg, ansPer
vars == <<state, readers, swap, cfg, persona, cfgAt, perAt, ansCfg, ansPer>>

States == {"idle", "running", "cancelling", "done", "cancelled"}
TypeOK == /\ state \in [Turns -> States]
          /\ readers \subseteq Turns
          /\ swap \in {"none", "requested", "writing"}
          /\ cfg \in 0..MaxGen /\ persona \in 0..MaxGen

Init == /\ state = [t \in Turns |-> "idle"] /\ readers = {} /\ swap = "none"
        /\ cfg = 0 /\ persona = 0
        /\ cfgAt = [t \in Turns |-> 0] /\ perAt = [t \in Turns |-> 0]
        /\ ansCfg = [t \in Turns |-> 0] /\ ansPer = [t \in Turns |-> 0]

\* A new reader queues behind a waiting writer (tokio RwLock is fair).
StartTurn(t) == /\ state[t] = "idle"
                /\ (UseGate => swap = "none")
                /\ state' = [state EXCEPT ![t] = "running"]
                /\ readers' = readers \cup {t}
                /\ cfgAt' = [cfgAt EXCEPT ![t] = cfg]
                /\ perAt' = [perAt EXCEPT ![t] = persona]
                /\ UNCHANGED <<swap, cfg, persona, ansCfg, ansPer>>

\* The turn answers with the live config and its own persona snapshot.
Answer(t) == /\ state[t] = "running"
             /\ state' = [state EXCEPT ![t] = "done"]
             /\ readers' = readers \ {t}
             /\ ansCfg' = [ansCfg EXCEPT ![t] = cfg]
             /\ ansPer' = [ansPer EXCEPT ![t] = perAt[t]]
             /\ UNCHANGED <<swap, cfg, persona, cfgAt, perAt>>

\* Settings swap / service.reload / household mutation: cancel first, then wait for the gate.
RequestSwap == /\ swap = "none" /\ cfg < MaxGen
               /\ swap' = "requested"
               /\ state' = IF CancelFirst
                           THEN [t \in Turns |-> IF state[t] = "running" THEN "cancelling" ELSE state[t]]
                           ELSE state
               /\ UNCHANGED <<readers, cfg, persona, cfgAt, perAt, ansCfg, ansPer>>

\* A cancelled turn observes its token and drops the read guard without answering.
CancelDone(t) == /\ state[t] = "cancelling"
                 /\ state' = [state EXCEPT ![t] = "cancelled"]
                 /\ readers' = readers \ {t}
                 /\ UNCHANGED <<swap, cfg, persona, cfgAt, perAt, ansCfg, ansPer>>

AcquireWrite == /\ swap = "requested"
                /\ (UseGate => readers = {})
                /\ swap' = "writing"
                /\ UNCHANGED <<state, readers, cfg, persona, cfgAt, perAt, ansCfg, ansPer>>

ApplySwap == /\ swap = "writing"
             /\ cfg' = cfg + 1 /\ swap' = "none"
             /\ UNCHANGED <<state, readers, persona, cfgAt, perAt, ansCfg, ansPer>>

\* persona.reload: atomic snapshot swap, no gate, never touches running turns.
PersonaReload == /\ persona < MaxGen /\ persona' = persona + 1
                 /\ UNCHANGED <<state, readers, swap, cfg, cfgAt, perAt, ansCfg, ansPer>>

Next == \/ \E t \in Turns : StartTurn(t) \/ Answer(t) \/ CancelDone(t)
        \/ RequestSwap \/ AcquireWrite \/ ApplySwap \/ PersonaReload

Spec == Init /\ [][Next]_vars
        /\ \A t \in Turns : WF_vars(CancelDone(t))
        /\ WF_vars(AcquireWrite) /\ WF_vars(ApplySwap)

\* Safety
GateExclusive == swap = "writing" => readers = {}
NoAnswerAcrossSwap == \A t \in Turns : state[t] = "done" => ansCfg[t] = cfgAt[t]
SnapshotPersona == \A t \in Turns : state[t] = "done" => ansPer[t] = perAt[t]
CancelledNeverAnswer == \A t \in Turns : state[t] = "cancelled" => t \notin readers
\* Liveness: a requested swap always completes even if a provider hangs forever.
SwapCompletes == (swap = "requested") ~> (swap = "none")
=============================================================================
