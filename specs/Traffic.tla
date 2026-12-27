------------------------------- MODULE Traffic ------------------------------
(* 1つの接続の通信量を1秒ごとに見て、1往復ずつにまとめる手順の仕様。        *)
(* 実装は crates/shoherd-core/src/traffic.rs                                 *)
(* OS が見せるのは、接続ができてからの合計だけ。測り始める前の分や、測るのを *)
(* やめていた間の分を、今の通信として数えないことを確かめる。また、応答が    *)
(* 途中で止まっても、1往復が分かれないことを確かめる。                       *)
(* 応答が長く止まった直後の小さな送信は、新しい依頼と見分けられない。これは  *)
(* 会話ログと突き合わせるときにまとめるので、ここでは起きないものとする。    *)
EXTENDS Naturals, Sequences

CONSTANTS
  MaxAsk,    \* 検査する依頼の数
  Pieces,    \* 1つの応答が届く回数
  Quiet,     \* 送信がこれだけ途切れた後の送信を、次の往復とみなす
  First,     \* 測り始めの値。"skip" は基準にする、"count" は通信として数える
  Restart,   \* 測るのをやめたとき、前の値を "forget"（忘れる）か "keep"（残す）
  Small      \* 受信の途中の小さな送信。"join" は同じ往復、"split" は次の往復

VARIABLES
  opened,    \* 接続があるか
  asked,     \* 送った依頼の数
  left,      \* 応答の残り
  out, in,   \* OS が見せる合計
  big, small, \* 前に見た後の、大きな送信と小さな送信の数
  fresh,     \* 前に見た後の通信の量。測るのをやめると捨てる
  on, primed, \* 測っているか。測り始めの値を見たか
  known,     \* 前に見た合計
  rows,      \* まとめた往復。`asks` は、入っている依頼
  open,      \* 最後の往復に、まだ足すか
  still,     \* 送信がない時間
  calm,      \* しばらく送信がなかった後に送った依頼
  truth      \* 数えるべき量

vars == <<opened, asked, left, out, in, big, small, fresh, on, primed, known,
          rows, open, still, calm, truth>>

None == [seen |-> FALSE, out |-> 0, in |-> 0]
Zero == [out |-> 0, in |-> 0]

Init == /\ opened = FALSE /\ asked = 0 /\ left = 0 /\ out = 0 /\ in = 0
        /\ big = 0 /\ small = 0 /\ fresh = Zero
        /\ on = FALSE /\ primed = FALSE /\ known = None
        /\ rows = <<>> /\ open = FALSE /\ still = Quiet /\ calm = {} /\ truth = Zero

Ask == /\ left = 0 /\ asked < MaxAsk
       /\ opened' = TRUE /\ asked' = asked + 1 /\ left' = Pieces
       /\ out' = out + 1 /\ big' = big + 1
       /\ fresh' = [fresh EXCEPT !.out = @ + 1]
       /\ calm' = (IF big = 0 /\ still >= Quiet THEN calm \cup {asked'} ELSE calm)
       /\ UNCHANGED <<in, small, on, primed, known, rows, open, still, truth>>
\* 受け取る側は、続きを受け取れることを知らせる小さな送信をすることがある。
Reply == \E sends \in {0, 1} :
         /\ left > 0 /\ left' = left - 1 /\ in' = in + 1
         /\ sends = 1 => still < Quiet
         /\ out' = out + sends /\ small' = small + sends
         /\ fresh' = [out |-> fresh.out + sends, in |-> fresh.in + 1]
         /\ UNCHANGED <<opened, asked, big, on, primed, known, rows, open, still,
                        calm, truth>>

Start == /\ ~on /\ on' = TRUE /\ primed' = FALSE
         /\ UNCHANGED <<opened, asked, left, out, in, big, small, fresh, known,
                        rows, open, still, calm, truth>>
Stop == /\ on /\ on' = FALSE /\ primed' = FALSE /\ open' = FALSE /\ still' = Quiet
        /\ known' = (IF Restart = "forget" THEN None ELSE known)
        /\ UNCHANGED <<opened, asked, left, out, in, big, small, fresh, rows,
                        calm, truth>>

Add(sent, got) ==
  LET next == \/ ~open
              \/ big > 0 /\ still >= Quiet
              \/ Small = "split" /\ small > 0
      asks == {n \in 1..asked : n > asked - big}
      row == [asks |-> asks, out |-> sent, in |-> got, first |-> ~open]
      last == rows[Len(rows)]
  IN rows' = (IF next THEN Append(rows, row)
              ELSE [rows EXCEPT ![Len(rows)] =
                      [asks |-> last.asks \cup asks, out |-> last.out + sent,
                       in |-> last.in + got, first |-> last.first]])

Look ==
  LET base == IF known.seen THEN known ELSE Zero
      sent == out - base.out
      got == in - base.in
      counts == primed \/ First = "count" \/ known.seen
  IN /\ on /\ primed' = TRUE
     /\ known' = (IF opened THEN [seen |-> TRUE, out |-> out, in |-> in] ELSE known)
     /\ IF counts /\ sent + got > 0
        THEN Add(sent, got) /\ open' = TRUE
        ELSE UNCHANGED <<rows, open>>
     /\ still' = (IF big > 0 THEN 0 ELSE IF still < Quiet THEN still + 1 ELSE still)
     /\ truth' = (IF primed THEN [out |-> truth.out + fresh.out, in |-> truth.in + fresh.in]
                  ELSE truth)
     /\ big' = 0 /\ small' = 0 /\ fresh' = Zero
     /\ UNCHANGED <<opened, asked, left, out, in, on, calm>>
\* 測っていない間の通信は、どこにも残らない。
Miss == /\ ~on /\ fresh # Zero /\ fresh' = Zero /\ big' = 0 /\ small' = 0
        /\ UNCHANGED <<opened, asked, left, out, in, on, primed, known, rows,
                       open, still, calm, truth>>

Next == Ask \/ Reply \/ Start \/ Stop \/ Look \/ Miss
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
RECURSIVE Sum(_, _)
Sum(list, field) == IF list = <<>> THEN 0
                    ELSE Head(list)[field] + Sum(Tail(list), field)

\* 測っている間に起きた通信を、ちょうど1回ずつ数える。
CountsOnce == Sum(rows, "out") = truth.out /\ Sum(rows, "in") = truth.in
\* 応答だけの往復は、依頼を測っていなかったときにだけできる。途中で止まった応答も、依頼と分かれない。
KeepsReply == \A n \in 1..Len(rows) : rows[n].asks = {} => rows[n].first
\* しばらく送信がなかった後の依頼は、前の往復に混ざらない。
SplitsAsks == \A n \in 1..Len(rows) : \A ask \in rows[n].asks \cap calm :
                \A other \in rows[n].asks : ask <= other
=============================================================================
