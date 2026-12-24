------------------------------ MODULE Terminate ------------------------------
(* 「プロセスを終了する」の仕様。実装は crates/capataz-service/src/terminate.rs *)
(* 確認画面を開いている間も、プロセスは終わり、PID は使い回され、             *)
(* 同じハーネスが `/clear` などで別のセッションに移る。                        *)
(* 持ち主の決め方が正しいことは前提にする。Codex は CodexMatch で確かめる。   *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  MaxGen,    \* 1つの PID が使い回される回数
  Recheck    \* 送る直前に調べ直す内容。"owner"、"identity"、"pid"

PIDs == {"harness", "child"}
\* gen は起動時刻にあたる。owner は、そのプロセスが今だれのものか。
Processes == [gen : 1..MaxGen, owner : {"mine", "other", "dead"}]

VARIABLES
  proc,     \* 実際のプロセス
  tracked,  \* Capataz がこのセッションのものとして覚えているプロセス
  phase,    \* idle / dialog / term / wait / offer / kill
  queue,    \* まだシグナルを送っていない対象
  sent,     \* 今回の操作で対象にしたプロセス
  mark,     \* 「Capataz から終了」の印
  hits,     \* シグナルを送った時点の持ち主の記録
  badMark   \* 対象が残っているのに印を付けたことがあるか

vars == <<proc, tracked, phase, queue, sent, mark, hits, badMark>>
procVars == <<proc>>
flowVars == <<phase, queue, sent, mark, hits, badMark>>

Alive(id) == proc[id[1]].gen = id[2] /\ proc[id[1]].owner # "dead"
Id(p) == <<p, proc[p].gen>>

\* 記録とプロセスの一覧から、このセッションのものを決め直した結果。
Attributed ==
  LET harness == proc["harness"]
      kept == {id \in tracked : Alive(id)}
      moved == \E id \in kept : id[1] = "harness" /\ harness.owner # "mine"
  IN IF harness.owner = "mine"
     THEN {id \in kept : id[1] = "child"} \cup {Id("harness")}
          \cup (IF proc["child"].owner = "mine" THEN {Id("child")} ELSE {})
     ELSE IF moved THEN {} ELSE kept

Init ==
  /\ proc = [p \in PIDs |-> [gen |-> 1, owner |-> "mine"]]
  /\ tracked = {} /\ phase = "idle" /\ queue = {} /\ sent = {}
  /\ mark = FALSE /\ hits = {} /\ badMark = FALSE

-----------------------------------------------------------------------------
\* 外で起きること
Set(p, gen, owner) ==
  /\ proc' = [proc EXCEPT ![p] = [gen |-> gen, owner |-> owner]]
  /\ UNCHANGED <<tracked, flowVars>>

Exit(p) == proc[p].owner # "dead" /\ Set(p, proc[p].gen, "dead")
Reuse(p) == /\ proc[p].owner = "dead" /\ proc[p].gen < MaxGen
            /\ Set(p, proc[p].gen + 1, "other")
Restart == /\ proc["harness"].owner = "dead" /\ proc["harness"].gen < MaxGen
           /\ Set("harness", proc["harness"].gen + 1, "mine")
Spawn == /\ proc["harness"].owner = "mine" /\ proc["child"].owner = "dead"
         /\ proc["child"].gen < MaxGen
         /\ Set("child", proc["child"].gen + 1, "mine")
\* 前の子プロセスは、起動したセッションのもののまま残る。
MoveSession == /\ proc["harness"].owner = "mine"
               /\ Set("harness", proc["harness"].gen, "other")
SpawnOther == /\ proc["harness"].owner = "other" /\ proc["child"].owner = "dead"
              /\ proc["child"].gen < MaxGen
              /\ Set("child", proc["child"].gen + 1, "other")

-----------------------------------------------------------------------------
\* Capataz の動き
Observe == tracked' = Attributed /\ UNCHANGED <<procVars, flowVars>>

Open == /\ phase = "idle" /\ Attributed # {}
        /\ tracked' = Attributed /\ phase' = "dialog"
        /\ UNCHANGED <<proc, queue, sent, mark, hits, badMark>>
Cancel == /\ phase = "dialog" /\ phase' = "idle"
          /\ UNCHANGED <<proc, tracked, queue, sent, mark, hits, badMark>>

Begin(from, to) ==
  /\ phase = from /\ phase' = to
  /\ tracked' = Attributed
  /\ queue' = Attributed
  /\ sent' = sent \cup Attributed
  /\ UNCHANGED <<proc, mark, hits, badMark>>
Confirm == Begin("dialog", "term")
Force == Begin("offer", "kill")

MaySignal(id) ==
  CASE Recheck = "owner" -> id \in Attributed
    [] Recheck = "identity" -> Alive(id)
    [] OTHER -> proc[id[1]].owner # "dead"

\* ハーネスを先に止め、別のツールを始めないようにする。
Signal(id) ==
  /\ phase \in {"term", "kill"} /\ id \in queue
  /\ id[1] = "child" => ~\E other \in queue : other[1] = "harness"
  /\ queue' = queue \ {id}
  /\ hits' = IF MaySignal(id) THEN hits \cup {proc[id[1]].owner} ELSE hits
  /\ \/ UNCHANGED proc                      \* 無視するか、終わるまでに時間がかかる
     \/ /\ MaySignal(id)
        /\ proc' = [proc EXCEPT ![id[1]].owner = "dead"]
  /\ UNCHANGED <<tracked, phase, sent, mark, badMark>>

Wait == /\ phase \in {"term", "kill"} /\ queue = {} /\ phase' = "wait"
        /\ UNCHANGED <<proc, tracked, queue, sent, mark, hits, badMark>>

\* 5秒後の確認。その間に増えた子プロセスも調べる。
Check ==
  LET left == Attributed IN
  /\ phase = "wait"
  /\ tracked' = left
  /\ phase' = IF left = {} THEN "idle" ELSE "offer"
  \* ハーネスが別のセッションに移ると left は空になるが、終わったわけではない。
  /\ mark' = (left = {} /\ \A id \in sent : ~Alive(id))
  /\ sent' = IF left = {} THEN {} ELSE sent
  /\ badMark' = (badMark \/ (mark' /\ \E id \in sent :
                               Alive(id) /\ proc[id[1]].owner = "mine"))
  /\ UNCHANGED <<proc, queue, hits>>

Decline == /\ phase = "offer" /\ phase' = "idle" /\ sent' = {}
           /\ UNCHANGED <<proc, tracked, queue, mark, hits, badMark>>

Flow == Cancel \/ Confirm \/ Wait \/ Check \/ Decline \/ (\E id \in queue : Signal(id))
Next ==
  \/ \E p \in PIDs : Exit(p) \/ Reuse(p)
  \/ Restart \/ Spawn \/ MoveSession \/ SpawnOther \/ Observe \/ Open \/ Force \/ Flow

\* 操作を始めたら、確認と後始末はいつか進む。
Spec == Init /\ [][Next]_vars /\ WF_vars(Cancel \/ Confirm) /\ WF_vars(Wait)
        /\ WF_vars(Check) /\ WF_vars(Decline) /\ WF_vars(\E id \in queue : Signal(id))

-----------------------------------------------------------------------------
TypeOK == proc \in [PIDs -> Processes]
\* 別のセッションやほかのプログラムのプロセスには、決してシグナルを送らない。
OnlyMine == hits \subseteq {"mine"}
\* 対象が残っている間は「終了した」と表示しない。
MarkMeansGone == ~badMark
\* 「終了中」のまま止まらない。その間は通知を止めているため。
AlwaysSettles == (phase \in {"term", "wait", "kill"}) ~> (phase \in {"idle", "offer"})
=============================================================================
