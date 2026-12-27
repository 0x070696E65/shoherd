---------------------------- MODULE TrafficOwner ----------------------------
(* 測った往復を、どのセッションのものか決めて保存する手順の仕様。            *)
(* 実装は crates/shoherd-service/src/network/recorder.rs                     *)
(* 通信は1秒ごとに測り、セッションとプロセスの対応は監視のたびに調べる。     *)
(* 往復が終わってから会話ログが見つかることも、調べる前にプロセスが終わる    *)
(* こともある。その間の往復を捨てず、二重に保存もしないことを確かめる。      *)
EXTENDS Naturals

CONSTANTS
  Lag,       \* 会話ログが見つかるまでの監視の回数の上限
  Hold,      \* 持ち主の分からない往復を、終わった後に残しておく監視の回数
  Keep       \* 終わったプロセスの持ち主を覚えておく監視の回数

VARIABLES
  mine,      \* エージェントのプロセスか。ほかのアプリも通信する
  alive,
  found,     \* 会話ログが見つかったか
  looks,     \* 監視した回数
  owner,     \* 持ち主を覚えているか
  ever,      \* 持ち主を一度でも見たか
  gone,      \* 持ち主のプロセスが見えなくなってからの監視の回数
  row,       \* "none"、"open"、"closed"、"dropped"
  owned,     \* 往復の持ち主を決めたか
  age,       \* 往復が終わってからの監視の回数
  saves      \* 保存した回数

vars == <<mine, alive, found, looks, owner, ever, gone, row, owned, age, saves>>

Init == /\ mine \in BOOLEAN /\ alive = TRUE /\ found = FALSE /\ looks = 0
        /\ owner = FALSE /\ ever = FALSE /\ gone = 0 /\ row = "none" /\ owned = FALSE
        /\ age = 0 /\ saves = 0

Open == /\ alive /\ row = "none" /\ row' = "open"
        /\ UNCHANGED <<mine, alive, found, looks, owner, ever, gone, owned, age, saves>>
Close == /\ row = "open" /\ row' = "closed"
         /\ UNCHANGED <<mine, alive, found, looks, owner, ever, gone, owned, age, saves>>
\* プロセスが終われば、接続も閉じる。会話ログは、終わる前に書かれている。
Exit == /\ alive /\ (mine => found \/ looks < Lag) /\ alive' = FALSE
        /\ found' = (found \/ mine)
        /\ row' = (IF row = "open" THEN "closed" ELSE row)
        /\ UNCHANGED <<mine, looks, owner, ever, gone, owned, age, saves>>
Write == /\ mine /\ ~found /\ found' = TRUE
         /\ UNCHANGED <<mine, alive, looks, owner, ever, gone, row, owned, age, saves>>

Watch ==
  LET sees == mine /\ found /\ alive
      stays == owner /\ gone < Keep
      knows == sees \/ stays
      decided == owned \/ (row # "none" /\ knows)
  IN /\ mine /\ ~found => looks < Lag
     /\ looks' = (IF looks < Lag THEN looks + 1 ELSE looks)
     /\ owner' = knows /\ ever' = (ever \/ sees)
     /\ gone' = (IF sees \/ ~knows THEN 0 ELSE gone + 1)
     /\ owned' = decided
     /\ IF row = "closed"
        THEN IF decided THEN /\ saves' = saves + 1 /\ row' = "none" /\ age' = 0
             ELSE /\ row' = (IF age >= Hold THEN "dropped" ELSE row)
                  /\ age' = (IF age >= Hold THEN age ELSE age + 1)
                  /\ UNCHANGED saves
        ELSE UNCHANGED <<row, age, saves>>
     /\ UNCHANGED <<mine, alive, found>>

\* 1つの往復だけを追う。
Next == (saves = 0 /\ Open) \/ Close \/ Exit \/ Write \/ Watch
Spec == Init /\ [][Next]_vars /\ WF_vars(Watch) /\ WF_vars(Close) /\ WF_vars(Write)

-----------------------------------------------------------------------------
\* エージェントの往復は、捨てない。ただし、一度も見ないうちに終わったプロセスのものは分からない。
KeepsOwn == mine /\ (ever \/ alive) => row # "dropped"
SavesOnce == saves <= 1
\* ほかのアプリの通信は、保存しない。
SkipsOthers == ~mine => saves = 0
\* 持ち主の分からない往復を、いつまでも残さない。
LetsGo == row = "closed" ~> row # "closed"
=============================================================================
