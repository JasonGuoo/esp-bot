------------------------------ MODULE SleepControl ------------------------------
EXTENDS Naturals
CONSTANT CheckToken, PendingAck
VARIABLES epoch, active, pending, state, mic, wake, badEffect, responseDone
vars == <<epoch,active,pending,state,mic,wake,badEffect,responseDone>>
Init == /\ epoch=1 /\ active=TRUE /\ pending=0 /\ state="Listening"
        /\ mic=TRUE /\ wake=TRUE /\ badEffect=FALSE /\ responseDone=FALSE
\* Semantic interpretation has produced a typed request; words are not modeled.
Propose == /\ active /\ pending=0 /\ pending'=epoch
           /\ UNCHANGED <<epoch,active,state,mic,wake,badEffect,responseDone>>
Cancel == /\ active /\ active'=FALSE /\ state'="Idle" /\ mic'=FALSE
          /\ UNCHANGED <<epoch,pending,wake,badEffect,responseDone>>
Wake == /\ epoch<3 /\ epoch'=epoch+1 /\ active'=TRUE /\ state'="Listening" /\ mic'=TRUE
        /\ UNCHANGED <<pending,wake,badEffect,responseDone>>
Deliver == /\ pending>0 /\ pending'=0
           /\ IF active /\ (~CheckToken \/ pending=epoch)
                 THEN /\ active'=FALSE /\ state'="Sleeping" /\ mic'=FALSE
                      /\ badEffect'=(badEffect \/ pending#epoch)
                 ELSE UNCHANGED <<active,state,mic,badEffect>>
           /\ UNCHANGED <<epoch,wake,responseDone>>
\* Playback/VAD/old completion cannot authorize a new conversation.
LateAudio == UNCHANGED vars
\* The RPC reply precedes the terminal event. An unmarked success is a
\* presentation completion on the real client, so it must stay pending.
ControlResponse == /\ pending>0 /\ active
                   /\ responseDone'=~PendingAck
                   /\ UNCHANGED <<epoch,active,pending,state,mic,wake,badEffect>>
Next == ControlResponse \/ Propose \/ Cancel \/ Wake \/ Deliver \/ LateAudio
Spec == Init /\ [][Next]_vars
ControlAckIsNotCompletion == ~responseDone
NoStaleControl == ~badEffect
SleepingIsQuiet == (state="Sleeping" => ~active /\ ~mic /\ wake)
NoUnauthorisedMic == (mic => active)
=================================================================================
