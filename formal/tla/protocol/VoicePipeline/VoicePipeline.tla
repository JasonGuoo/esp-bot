---- MODULE VoicePipeline ----
EXTENDS Naturals
CONSTANT EarlyCommit
\* tail counts sustained soft evidence during the tentative pause. A tick
\* is an observation, not an absolute time. PCM is in bounded frame units.
VARIABLES state, ready, tail, produced, sent, eof, image, rendered, ahead
vars == <<state,ready,tail,produced,sent,eof,image,rendered,ahead>>
\* The second producer can finish early. Later segments reuse the same ordered handoff.
Init == /\ ahead = "pending" /\ state = "arming" /\ ready = FALSE /\ tail = 0
        /\ produced = 0 /\ sent = 0 /\ eof = FALSE /\ image \in BOOLEAN /\ rendered = FALSE
Input == /\ UNCHANGED ahead
         /\ \/ /\ state = "arming" /\ state' = "listen" /\ ready' = TRUE /\ tail' = 0
            \/ /\ state = "listen" /\ ready /\ state' = "voice" /\ UNCHANGED <<ready,tail>>
            \/ /\ state = "voice" /\ state' = "pause" /\ tail' = 0 /\ UNCHANGED ready
            \/ /\ state = "pause" /\ tail < 3 /\ tail' = tail + 1 /\ UNCHANGED <<state,ready>>
            \/ /\ state = "pause" /\ tail >= 2 /\ state' = "voice" /\ tail' = 0 /\ UNCHANGED ready
            \/ /\ state = "pause" /\ (EarlyCommit \/ tail < 2) /\ state' = "play" /\ ready' = FALSE /\ UNCHANGED tail
         /\ UNCHANGED <<produced,sent,eof,rendered>>
Output == /\ state = "play" /\ UNCHANGED <<ready,tail,ahead>>
          /\ \/ /\ ~eof /\ produced < 4 /\ produced' = produced + 1 /\ UNCHANGED <<state,sent,eof,rendered>>
             \/ /\ ~eof /\ produced > 0 /\ eof' = TRUE /\ UNCHANGED <<state,sent,produced,rendered>>
             \/ /\ ~rendered /\ rendered' = TRUE /\ UNCHANGED <<state,sent,produced,eof>>
             \/ /\ (~image \/ rendered) /\ sent < produced /\ (eof \/ sent + 1 < produced)
                /\ sent' = sent + 1 /\ UNCHANGED <<state,produced,eof,rendered>>
             \/ /\ eof /\ sent = produced /\ rendered /\ ahead = "sent" /\ state' = "done"
                /\ UNCHANGED <<sent,produced,eof,rendered>>
Second == /\ state = "play" /\ UNCHANGED <<ready,tail,produced,sent,eof,rendered,state>>
          /\ \/ /\ ahead = "pending" /\ ahead' = "ready"
             \/ /\ ahead = "ready" /\ eof /\ sent = produced /\ rendered /\ ahead' = "second"
             \/ /\ ahead = "second" /\ ahead' = "sent"
Stop == /\ UNCHANGED ahead /\ state' = "stopped" /\ ready' = FALSE /\ UNCHANGED <<sent,produced,tail,eof,rendered>>
Hint == /\ UNCHANGED ahead /\ state = "voice" /\ ready
        /\ \E lag \in 0..5, age \in 0..80, drained \in BOOLEAN, same \in BOOLEAN:
            IF same /\ drained /\ lag <= 4 /\ age < 80
            THEN /\ state' = "play" /\ ready' = FALSE
            ELSE UNCHANGED <<state,ready>>
        /\ UNCHANGED <<tail,produced,sent,eof,rendered>>
Next == /\ UNCHANGED image /\ (Input \/ Output \/ Second \/ Stop \/ Hint)
Safe == /\ (ahead \in {"second","sent"} => eof /\ sent = produced /\ rendered)
        /\ (state = "play" => tail < 2 /\ ~ready)
        /\ (sent > 0 => ~image \/ rendered)
        /\ sent <= produced /\ (state = "done" => rendered /\ eof /\ sent = produced)
        /\ (state = "stopped" => ~ready)
Spec == Init /\ [][Next]_vars /\ WF_vars((Output \/ Second) /\ UNCHANGED image)
Settles == (state = "play") ~> (state \in {"stopped","done"})
====
