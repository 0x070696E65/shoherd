-------------------------------- MODULE Trash --------------------------------
(* 「ゴミ箱に移す」の仕様。実装は crates/shoherd-service/src/disk.rs         *)
(* 確認画面を開いてから移し終えるまでの間に、ファイルは書き換えられ、消え、 *)
(* 会話は再び使われ始める。                                                  *)
(* ゴミ箱に移せない OpenCode の会話は、公式のコマンドで完全に消す。手順は同 *)
(* じだが、コマンドが動き出すまでの1〜2秒は、使われ始めたことに気付けない。 *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  Files,
  MaxVersion,  \* 1つのファイルが書き換えられる回数
  Recheck      \* 移す直前にもう一度調べるか

VARIABLES
  version,   \* 今の内容。0 は存在しない
  inUse,     \* 使用中の会話のファイルと、動いているプロジェクトの作ったフォルダ
  plan,      \* 確認画面に出した内容（ファイルごとの version。0 は対象外）
  phase,     \* idle / dialog / moving
  queue,     \* まだ移していないもの
  moved, failed, skipped,   \* 結果。画面に分けて表示する
  aborted,
  wrong      \* 移してはいけないものを移したことがあるか

vars == <<version, inUse, plan, phase, queue, moved, failed, skipped, aborted, wrong>>
fileVars == <<version, inUse>>
None == [f \in Files |-> 0]
Planned == {f \in Files : plan[f] # 0}

Init ==
  /\ version = [f \in Files |-> 1] /\ inUse = {}
  /\ plan = None /\ phase = "idle" /\ queue = {}
  /\ moved = {} /\ failed = {} /\ skipped = {} /\ aborted = FALSE /\ wrong = FALSE

Outside == UNCHANGED <<plan, phase, queue, moved, failed, skipped, aborted, wrong>>
Edit(f) == /\ version[f] \in 1..(MaxVersion - 1)
           /\ version' = [version EXCEPT ![f] = @ + 1]
           /\ UNCHANGED inUse /\ Outside
Vanish(f) == /\ version[f] # 0 /\ version' = [version EXCEPT ![f] = 0]
             /\ inUse' = inUse \ {f} /\ Outside
Use(f) == /\ version[f] # 0 /\ f \notin inUse /\ inUse' = inUse \cup {f}
          /\ UNCHANGED version /\ Outside
Release(f) == f \in inUse /\ inUse' = inUse \ {f} /\ UNCHANGED version /\ Outside

Open ==
  /\ phase = "idle"
  /\ plan' = [f \in Files |-> IF f \in inUse THEN 0 ELSE version[f]]
  /\ plan' # None
  /\ phase' = "dialog"
  /\ moved' = {} /\ failed' = {} /\ skipped' = {} /\ aborted' = FALSE
  /\ UNCHANGED <<fileVars, queue, wrong>>
Cancel == /\ phase = "dialog" /\ phase' = "idle" /\ plan' = None
          /\ UNCHANGED <<fileVars, queue, moved, failed, skipped, aborted, wrong>>

\* 新しく使用中になったものを除き、残りが確認したときと違えば何も移さない。
Confirm ==
  LET busy == Planned \cap inUse
      rest == Planned \ busy
      same == \A f \in rest : version[f] = plan[f]
  IN
  /\ phase = "dialog"
  /\ skipped' = busy
  /\ aborted' = ~same
  /\ queue' = IF same THEN rest ELSE {}
  /\ phase' = IF same /\ rest # {} THEN "moving" ELSE "idle"
  /\ plan' = IF same /\ rest # {} THEN plan ELSE None
  /\ UNCHANGED <<fileVars, moved, failed, wrong>>

\* 移すのは1件ずつ。途中の失敗では残りを続け、結果を分けて返す。
Move(f) ==
  LET fine == version[f] = plan[f] /\ f \notin inUse
      goes == version[f] # 0 /\ (fine \/ ~Recheck)
  IN
  /\ phase = "moving" /\ f \in queue
  /\ queue' = queue \ {f}
  /\ \/ /\ goes
        /\ version' = [version EXCEPT ![f] = 0] /\ inUse' = inUse \ {f}
        /\ moved' = moved \cup {f} /\ wrong' = (wrong \/ ~fine)
        /\ UNCHANGED failed
     \/ /\ failed' = failed \cup {f}     \* 権限不足など、いつでも失敗しうる
        /\ UNCHANGED <<fileVars, moved, wrong>>
  /\ phase' = IF queue' = {} THEN "idle" ELSE "moving"
  /\ UNCHANGED <<plan, skipped, aborted>>

Next == \/ \E f \in Files : Edit(f) \/ Vanish(f) \/ Use(f) \/ Release(f) \/ Move(f)
        \/ Open \/ Cancel \/ Confirm
Spec == Init /\ [][Next]_vars /\ WF_vars(\E f \in Files : Move(f))

-----------------------------------------------------------------------------
\* 確認した内容と違うもの、使用中のものは移さない。
OnlyConfirmed == ~wrong
\* 確認していないファイルには触らない。
OnlyPlanned == phase = "moving" => (queue \cup moved \cup failed) \subseteq Planned
\* 中止したときは1件も移していない。
AbortMovesNothing == aborted => moved = {}
\* 終わったとき、確認した全件がどれか1つの結果に入る。
EverythingReported ==
  (phase = "moving") =>
    (Planned = queue \cup moved \cup failed \cup skipped
     /\ moved \cap failed = {} /\ moved \cap skipped = {})
Finishes == (phase = "moving") ~> (phase = "idle")
=============================================================================
