------------------------------- MODULE Login -------------------------------
(* 1つのツールに、アプリからログインするときの仕様。                         *)
(* 実装は crates/shoherd-service/src/login.rs                                *)
(* ブラウザでログインが終わるまで、ツールのコマンドを動かしたまま待つ。      *)
(* 利用者は、待っている間にやめても、別のアカウントで始め直しても、アプリを  *)
(* 終えてもよい。どの順で起きても、コマンドを2つ動かさず、残さず、始めた    *)
(* ものに必ず答えることを確かめる。ブラウザに出たコードを貼り付けるツールで  *)
(* は、コードを別のアカウントのコマンドに渡さないことも確かめる。            *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 終わらせたコマンドは、必ず終わる。                                      *)
(* - アプリを終えた後に、新しい頼みごとは来ない。                            *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  Requests,   \* 頼みごと。同じツールの、同じアカウントのことも、別のこともある
  Limit,      \* 待つ時間の上限
  Replaces,   \* "after" は今の規則。"before" は、前のコマンドが終わる前に次を始める規則
  Stops,      \* "own" は今の規則。"any" は、時間切れのときに、その時動いているものを止める規則
  Waits,      \* "limited" は今の規則。"forever" は、終わるまで待つ規則
  Gives       \* "own" は今の規則。"any" は、コードをその時動いているものに渡す規則

VARIABLES
  open,       \* アプリが動いているか
  current,    \* 今のコマンドを始めた頼みごと。なければ 0
  alive,      \* コマンドが動いている頼みごと
  ended,      \* コマンドが自分で終わったときの結果。"no"、"good"、"bad"
  stopped,    \* アプリが止めた理由。"no"、"user"、"newer"、"late"、"quit"
  result,     \* "idle"、"waiting" と、答えた後の "signed-in"、"failed"、"timed-out"、"cancelled"
  clock,      \* 始めてからの時間
  mixed       \* 別のアカウントのコマンドに、コードを渡したか

vars == <<open, current, alive, ended, stopped, result, clock, mixed>>

Accounts == {0, 1}
Account(r) == r % 2

Init ==
  /\ open = TRUE /\ current = 0 /\ alive = {}
  /\ ended = [r \in Requests |-> "no"] /\ stopped = [r \in Requests |-> "no"]
  /\ result = [r \in Requests |-> "idle"] /\ clock = [r \in Requests |-> 0]
  /\ mixed = FALSE

Mark(r, why) == IF r \in alive THEN [stopped EXCEPT ![r] = why] ELSE stopped
Answer(r, what) == result' = [result EXCEPT ![r] = what]

-----------------------------------------------------------------------------
\* アプリ
Start(r) ==
  /\ open /\ result[r] = "idle"
  /\ alive' = (IF Replaces = "after" THEN alive \ {current} ELSE alive) \union {r}
  /\ stopped' = IF Replaces = "after" THEN Mark(current, "newer") ELSE stopped
  /\ current' = r /\ Answer(r, "waiting")
  /\ UNCHANGED <<open, ended, clock, mixed>>
\* コマンドが見つからないなど。前のものは、もう止めている。
CannotStart(r) ==
  /\ open /\ result[r] = "idle"
  /\ alive' = alive \ {current} /\ stopped' = Mark(current, "newer")
  /\ current' = 0 /\ Answer(r, "failed")
  /\ UNCHANGED <<open, ended, clock, mixed>>
Observe(r) ==
  /\ result[r] = "waiting" /\ current = r /\ ended[r] # "no"
  /\ current' = 0 /\ Answer(r, IF ended[r] = "good" THEN "signed-in" ELSE "failed")
  /\ UNCHANGED <<open, alive, ended, stopped, clock, mixed>>
\* 自分のものでなくなっていれば、止められたか、次が始まっている。
Notice(r) ==
  /\ result[r] = "waiting" /\ current # r /\ (Stops = "own" \/ clock[r] < Limit)
  /\ alive' = alive \ {r} /\ stopped' = Mark(r, "newer") /\ Answer(r, "cancelled")
  /\ UNCHANGED <<open, current, ended, clock, mixed>>
GiveUp(r) ==
  /\ Waits = "limited" /\ result[r] = "waiting" /\ clock[r] = Limit /\ ended[r] = "no"
  /\ Stops = "own" => current = r
  /\ alive' = alive \ {current} /\ stopped' = Mark(current, "late")
  /\ current' = 0 /\ Answer(r, "timed-out")
  /\ UNCHANGED <<open, ended, clock, mixed>>

-----------------------------------------------------------------------------
\* 利用者と、ツールのコマンド
Cancel ==
  /\ open /\ current # 0
  /\ alive' = alive \ {current} /\ stopped' = Mark(current, "user") /\ current' = 0
  /\ UNCHANGED <<open, ended, result, clock, mixed>>
\* ブラウザに出たコードを貼り付ける。その間に、別のアカウントで始め直しているかもしれない。
Enter(a) ==
  /\ open /\ current # 0 /\ (Gives = "own" => Account(current) = a)
  /\ mixed' = (mixed \/ Account(current) # a)
  /\ UNCHANGED <<open, current, alive, ended, stopped, result, clock>>
Quit ==
  /\ open /\ open' = FALSE
  /\ alive' = alive \ {current} /\ stopped' = Mark(current, "quit") /\ current' = 0
  /\ UNCHANGED <<ended, result, clock, mixed>>
Finish(r) ==
  /\ r \in alive /\ alive' = alive \ {r}
  /\ \E how \in {"good", "bad"}: ended' = [ended EXCEPT ![r] = how]
  /\ UNCHANGED <<open, current, stopped, result, clock, mixed>>
Tick ==
  /\ \E r \in Requests: result[r] = "waiting" /\ clock[r] < Limit
  /\ clock' = [r \in Requests |->
       IF result[r] = "waiting" /\ clock[r] < Limit THEN clock[r] + 1 ELSE clock[r]]
  /\ UNCHANGED <<open, current, alive, ended, stopped, result, mixed>>

Next ==
  \/ \E r \in Requests: Start(r) \/ CannotStart(r) \/ Observe(r) \/ Notice(r) \/ GiveUp(r) \/ Finish(r)
  \/ \E a \in Accounts: Enter(a)
  \/ Cancel \/ Quit \/ Tick
Spec == Init /\ [][Next]_vars /\ WF_vars(Tick)
             /\ \A r \in Requests: WF_vars(Observe(r)) /\ WF_vars(Notice(r)) /\ WF_vars(GiveUp(r))

-----------------------------------------------------------------------------
\* Codex は決まったポートで結果を待つので、2つは動かせない。
OneAtATime == Cardinality(alive) <= 1
\* 誰も待っていないコマンドを残さない。
NoneLeft == /\ ~open => alive = {}
            /\ \A r \in alive: result[r] = "waiting"
\* ほかの頼みごとの時間切れで、始めたばかりのものを止めない。
OwnTime == \A r \in Requests: stopped[r] = "late" => clock[r] = Limit
ToldRight == \A r \in Requests:
  /\ result[r] = "signed-in" => ended[r] = "good"
  /\ result[r] = "timed-out" => ended[r] = "no"
OwnCode == ~mixed
AlwaysAnswered == \A r \in Requests: result[r] = "waiting" ~> result[r] \notin {"idle", "waiting"}
=============================================================================
