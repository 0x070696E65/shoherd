------------------------------ MODULE Handout ------------------------------
(* `shoherd mcp` が会話の中身を書き出すフォルダの、作り方と消し方の仕様。    *)
(* 実装は crates/shoherd-service/src/handout.rs の Handout                   *)
(* 1つの Run が、1回の起動に当たる。フォルダは、起動ごとに別の名前で作る。   *)
EXTENDS FiniteSets

CONSTANTS
  Run,     \* 起動。同時に動くことも、続けて動くこともある
  Gate,    \* 全体の鍵。TRUE なら、残りを消す間と、フォルダを作って自分の鍵をかけるまで持つ
  Refuse   \* TRUE なら、消し始めた後は書かず、書いている間は消さない

Nobody == "nobody"

VARIABLES
  step,     \* 起動ごとの進み具合
  folder,   \* "none"、"empty"、"file"
  held,     \* 自分のフォルダに鍵をかけているか。OS の鍵なので、止まれば外れる
  gate,     \* 全体の鍵を持つ起動
  writing,  \* 道具の1つが、書くと決めてから書き終えるまで
  crashed,  \* 強制的に止められたか
  before    \* 自分が始まったときに、もう終わっていた起動

vars == <<step, folder, held, gate, writing, crashed, before>>

Init == /\ step = [r \in Run |-> "idle"] /\ folder = [r \in Run |-> "none"]
        /\ held = [r \in Run |-> FALSE] /\ gate = Nobody
        /\ writing = [r \in Run |-> FALSE] /\ crashed = [r \in Run |-> FALSE]
        /\ before = [r \in Run |-> {}]

Go(r, next) == step' = [step EXCEPT ![r] = next]
Enter(r) == /\ Gate => gate = Nobody
            /\ gate' = IF Gate THEN r ELSE gate
Leave(r) == gate' = IF gate = r THEN Nobody ELSE gate

Start(r) == /\ step[r] = "idle" /\ Go(r, "sweeping") /\ Enter(r)
            /\ before' = [before EXCEPT ![r] = {s \in Run: step[s] = "ended"}]
            /\ UNCHANGED <<folder, held, writing, crashed>>

\* 鍵のかかっていないフォルダは、止まったものの残りとみなす。
Sweep(r) == /\ step[r] = "sweeping" /\ Go(r, "ready") /\ Leave(r)
            /\ folder' = [s \in Run |-> IF held[s] THEN folder[s] ELSE "none"]
            /\ UNCHANGED <<held, writing, crashed, before>>

\* 中身を返す道具が初めて呼ばれるまで、フォルダは作らない。
Make(r) == /\ step[r] = "ready" /\ Go(r, "making") /\ Enter(r)
           /\ folder' = [folder EXCEPT ![r] = "empty"]
           /\ UNCHANGED <<held, writing, crashed, before>>
Hold(r) == /\ step[r] = "making" /\ Go(r, "serving") /\ Leave(r)
           /\ held' = [held EXCEPT ![r] = TRUE]
           /\ UNCHANGED <<folder, writing, crashed, before>>

Decide(r) == /\ step[r] = "serving" /\ ~writing[r]
             /\ writing' = [writing EXCEPT ![r] = TRUE]
             /\ UNCHANGED <<step, folder, held, gate, crashed, before>>
Write(r) == /\ writing[r] /\ writing' = [writing EXCEPT ![r] = FALSE]
            /\ folder' = [folder EXCEPT ![r] = "file"]
            /\ UNCHANGED <<step, held, gate, crashed, before>>

Remove(r) == /\ step[r] \in {"ready", "serving"} /\ Go(r, "removed")
             /\ Refuse => ~writing[r]
             /\ folder' = [folder EXCEPT ![r] = "none"]
             /\ UNCHANGED <<held, gate, writing, crashed, before>>

Stop(r) == /\ Go(r, "ended") /\ Leave(r)
           /\ held' = [held EXCEPT ![r] = FALSE]
           /\ writing' = [writing EXCEPT ![r] = FALSE]
           /\ UNCHANGED <<folder, before>>
End(r) == step[r] = "removed" /\ Stop(r) /\ UNCHANGED crashed
Crash(r) == /\ step[r] \notin {"idle", "ended"} /\ Stop(r)
            /\ crashed' = [crashed EXCEPT ![r] = TRUE]

Next == \E r \in Run: \/ Start(r) \/ Sweep(r) \/ Make(r) \/ Hold(r) \/ Decide(r)
                      \/ Write(r) \/ Remove(r) \/ End(r) \/ Crash(r)
Spec == Init /\ [][Next]_vars

\* 使っているフォルダを、別の起動に消されない。
OwnFolderStays == \A r \in Run: step[r] = "serving" => folder[r] # "none"
\* 普通に終われば、何も残さない。
NothingIsLeft == \A r \in Run: step[r] = "ended" /\ ~crashed[r] => folder[r] = "none"
\* 強制的に止められて残ったものは、次に始まったものが消す。
LeftoversGo == \A r \in Run: step[r] \in {"ready", "making", "serving"} =>
                 \A s \in before[r]: folder[s] = "none"
=============================================================================
