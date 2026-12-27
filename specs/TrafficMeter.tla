----------------------------- MODULE TrafficMeter ----------------------------
(* OS が見せる合計から、1秒ごとに増えた通信量を取り出す手順の仕様。          *)
(* 実装は crates/shoherd-core/src/traffic.rs の Meter                        *)
(* OS は、開いている接続ごとの合計と、プロセス全体の合計を見せる。全体には、 *)
(* 閉じた接続の分も入る。終わったプロセスも、接続のない形でしばらく残る。    *)
(* 見ている間に開いて閉じた接続も含めて、通信をちょうど1回ずつ数えることを  *)
(* 確かめる。                                                                *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  Lines,     \* 接続
  MaxSent,   \* 1つの接続の通信の上限
  MaxLooks,  \* 見る回数の上限
  Rest       \* 接続の分を除いた残り。"difference" は前に見た合計との差で求める、
             \* "ignore" は数えない、"recount" は接続が見えなければ合計を数え直す

VARIABLES
  line,      \* 接続ごとに "none"、"open"、"closed"
  sent,      \* 接続ごとの合計
  primed,    \* 測り始めの値を見たか
  seen,      \* 前に見えた接続
  known,     \* 前に見た、接続ごとの合計
  whole,     \* 前に見た、プロセス全体の合計
  counted,   \* 数えた量
  truth,     \* 測り始めてから、最後に見るまでの通信の量
  looks

vars == <<line, sent, primed, seen, known, whole, counted, truth, looks>>

RECURSIVE Sum(_, _)
Sum(amount, lines) == IF lines = {} THEN 0
                      ELSE LET one == CHOOSE one \in lines : TRUE
                           IN amount[one] + Sum(amount, lines \ {one})
Total == Sum(sent, Lines)
Shown == {one \in Lines : line[one] = "open"}

Init == /\ line = [one \in Lines |-> "none"] /\ sent = [one \in Lines |-> 0]
        /\ primed = FALSE /\ seen = {} /\ known = [one \in Lines |-> 0]
        /\ whole = 0 /\ counted = 0 /\ truth = 0 /\ looks = 0

Open(one) == /\ line[one] = "none" /\ line' = [line EXCEPT ![one] = "open"]
             /\ UNCHANGED <<sent, primed, seen, known, whole, counted, truth, looks>>
Send(one) == /\ line[one] = "open" /\ sent[one] < MaxSent
             /\ sent' = [sent EXCEPT ![one] = @ + 1]
             /\ UNCHANGED <<line, primed, seen, known, whole, counted, truth, looks>>
Close(one) == /\ line[one] = "open" /\ line' = [line EXCEPT ![one] = "closed"]
              /\ UNCHANGED <<sent, primed, seen, known, whole, counted, truth, looks>>

Look ==
  LET lines == Sum([one \in Lines |-> sent[one] - (IF one \in seen THEN known[one] ELSE 0)],
                   Shown)
      rest == CASE Rest = "difference" -> (Total - whole) - lines
                [] Rest = "ignore" -> 0
                [] Rest = "recount" -> IF Shown = {} /\ seen = {} /\ counted # Total
                                       THEN Total ELSE 0
  IN /\ looks < MaxLooks /\ looks' = looks + 1
     /\ primed' = TRUE /\ seen' = Shown /\ whole' = Total
     /\ known' = [one \in Lines |-> IF one \in Shown THEN sent[one] ELSE 0]
     /\ counted' = (IF primed THEN counted + lines + rest ELSE 0)
     /\ truth' = (IF primed THEN truth + (Total - whole) ELSE 0)
     /\ UNCHANGED <<line, sent>>

Next == Look \/ \E one \in Lines : Open(one) \/ Send(one) \/ Close(one)
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
CountsOnce == counted = truth
=============================================================================
