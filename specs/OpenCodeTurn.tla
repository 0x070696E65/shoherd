---------------------------- MODULE OpenCodeTurn ----------------------------
(* OpenCode の処理が終わったかと、許可を待っているかの判定の仕様。            *)
(* 実装は crates/shoherd-adapters/src/opencode.rs の is_working と            *)
(* crates/shoherd-service/src/processes.rs の opencode_activity               *)
(* 処理の始まりと終わりは DB に書かれ、1度に読める。応答を終えた後でも、      *)
(* 裏のサブエージェントが終わると、親は自分で次の処理を始める。               *)
(* 許可を求めたことは、書かれない。ツールが「動いている」と書かれてから、     *)
(* 一定の時間がたっても、プロセスが何も動き出さないことから決める。           *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - サブエージェントが終わってから、親が次の処理を始めるまでは、             *)
(*   Lag より短い。                                                           *)
(* - 許可が要らないか、許可された後のコマンドは、Launch より短い時間で        *)
(*   動き出し、終わったことは、プロセスが消えるより先に書かれる。             *)
EXTENDS Naturals

CONSTANTS
  MaxTime,
  Launch,   \* コマンドが動き出すのを待つ時間
  Lag,      \* 親が結果を受け取るのを待つ時間
  Rule      \* "all" は今の規則。"no-lag" は Lag を待たず、"no-process" は動いている
            \* プロセスを見ず、"hasty" は Launch を待たない

VARIABLES
  now,
  parent,   \* "idle"、"busy"
  child,    \* "none"、"open"、"done"（親がまだ結果を受けていない）
  doneAt,   \* サブエージェントが終わった時刻
  tool,     \* "none"、"asked"（許可を待つ）、"starting"（許可が要らない）、
            \* "running"（プロセスが動いている）
  calledAt, \* DB にある、ツールが「動いている」と書かれた時刻
  readyAt,  \* 許可が要らないと決まった時刻
  verdict,  \* 監視の結果。"none"、"running"、"waiting"、"completed"
  fresh     \* 監視してから、何も起きず、時間も過ぎていないか

vars == <<now, parent, child, doneAt, tool, calledAt, readyAt, verdict, fresh>>

Init == /\ now = 0 /\ parent = "idle" /\ child = "none" /\ doneAt = 0
        /\ tool = "none" /\ calledAt = 0 /\ readyAt = 0
        /\ verdict = "none" /\ fresh = FALSE

-----------------------------------------------------------------------------
\* 仮定した時間を過ぎる前に、必ず次に進む。
Pass == /\ now < MaxTime
        /\ ~(child = "done" /\ parent = "idle" /\ now + 1 >= doneAt + Lag)
        /\ ~(tool = "starting" /\ now + 1 >= readyAt + Launch)
        /\ now' = now + 1 /\ fresh' = FALSE
        /\ UNCHANGED <<parent, child, doneAt, tool, calledAt, readyAt, verdict>>

Act == fresh' = FALSE /\ UNCHANGED <<now, verdict>>

\* 指示か、サブエージェントの結果を受けて始める。
Start == /\ parent = "idle" /\ parent' = "busy"
         /\ child' = (IF child = "done" THEN "none" ELSE child)
         /\ Act /\ UNCHANGED <<doneAt, tool, calledAt, readyAt>>
Spawn == /\ parent = "busy" /\ child = "none" /\ tool = "none" /\ child' = "open"
         /\ Act /\ UNCHANGED <<parent, doneAt, tool, calledAt, readyAt>>
\* 応答の途中で受けた結果は、その応答の中で使う。
End == /\ parent = "busy" /\ (tool = "none" \/ child = "open") /\ parent' = "idle"
       /\ child' = (IF child = "done" THEN "none" ELSE child)
       /\ Act /\ UNCHANGED <<doneAt, tool, calledAt, readyAt>>
Finish == /\ child = "open" /\ tool = "none" /\ child' = "done" /\ doneAt' = now
          /\ Act /\ UNCHANGED <<parent, tool, calledAt, readyAt>>
\* ツールは、親かサブエージェントのどちらかが使う。
Call == /\ (parent = "busy" \/ child = "open") /\ tool = "none"
        /\ tool' \in {"asked", "starting"} /\ calledAt' = now /\ readyAt' = now
        /\ Act /\ UNCHANGED <<parent, child, doneAt>>
\* 許可した後に動き出すまでの間も「許可待ち」のままにする。短いので、害はない。
Launched == /\ tool \in {"asked", "starting"} /\ tool' = "running"
            /\ Act /\ UNCHANGED <<parent, child, doneAt, calledAt, readyAt>>
Returned == /\ tool = "running" /\ tool' = "none"
            /\ Act /\ UNCHANGED <<parent, child, doneAt, calledAt, readyAt>>

-----------------------------------------------------------------------------
Watch ==
  LET isLate == Rule = "hasty" \/ now - calledAt >= Launch
      hasProcess == Rule # "no-process" /\ tool = "running"
      isAsking == tool # "none" /\ isLate /\ ~hasProcess
      isHeld == \/ child = "open"
                \/ child = "done" /\ Rule # "no-lag" /\ now - doneAt < Lag
  IN
  /\ verdict' = (CASE isAsking -> "waiting"
                   [] parent = "busy" \/ isHeld -> "running"
                   [] OTHER -> "completed")
  /\ fresh' = TRUE
  /\ UNCHANGED <<now, parent, child, doneAt, tool, calledAt, readyAt>>

Next == Pass \/ Start \/ Spawn \/ End \/ Finish \/ Call \/ Launched \/ Returned \/ Watch
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
IsOver == parent = "idle" /\ child = "none"
\* 続いている処理を、完了として知らせない。
NoFalseCompletion == (fresh /\ verdict = "completed") => IsOver
CompletionIsNoticed == (fresh /\ IsOver) => verdict = "completed"
\* 動いているコマンドを、許可待ちとして知らせない。
NoFalseAsking == (fresh /\ verdict = "waiting") => tool = "asked"
\* 許可を待ち続けていれば、必ず気づく。
AskingIsNoticed ==
  (fresh /\ tool = "asked" /\ now - calledAt >= Launch) => verdict = "waiting"
=============================================================================
