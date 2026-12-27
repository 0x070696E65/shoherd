----------------------------- MODULE Attention -----------------------------
(* メニューバーに出す「新しく終わった」印の仕様。                            *)
(* 実装は crates/shoherd-core/src/attention.rs                               *)
(* 1つのセッションについて、終わる、見る、メニューを開閉する、が監視の間に   *)
(* どの順で起きても、気づいていない完了の印を消さないことを確かめる。        *)
EXTENDS Naturals

CONSTANTS
  MaxTurn,   \* 検査する処理の回数
  Clear      \* 閉じたときに消す範囲。"shown" は開いたときにあった印、"all" はすべて

VARIABLES
  busy,      \* 処理中か
  turn,      \* 何回目の処理か
  seen,      \* 利用者が結果を見た、最後の処理
  mark,      \* 印を付けた処理。0 はなし
  open,      \* メニューが開いているか
  shown,     \* メニューを開いたときにあった印
  reported,  \* 監視が最後に見つけた完了
  lost,      \* 気づかれていない完了の印を消したことがあるか
  fresh      \* 直前の操作が監視か

vars == <<busy, turn, seen, mark, open, shown, reported, lost, fresh>>

Init == /\ busy = TRUE /\ turn = 1 /\ seen = 0 /\ mark = 0 /\ open = FALSE
        /\ shown = 0 /\ reported = 0 /\ lost = FALSE /\ fresh = FALSE

Finish == /\ busy /\ busy' = FALSE /\ fresh' = FALSE
          /\ UNCHANGED <<turn, seen, mark, open, shown, reported, lost>>
\* 次の指示を送った。前の結果は見たとみなす。
Prompt == /\ ~busy /\ turn < MaxTurn /\ busy' = TRUE /\ turn' = turn + 1
          /\ seen' = turn /\ fresh' = FALSE
          /\ UNCHANGED <<mark, open, shown, reported, lost>>
\* 元のツールで、そのセッションを見た。
Visit == /\ ~busy /\ seen' = turn /\ fresh' = FALSE
         /\ UNCHANGED <<busy, turn, mark, open, shown, reported, lost>>

\* 監視。新しい完了に印を付け、見終わったものと、次の処理が始まったものの印を外す。
Tick ==
  LET isNew == ~busy /\ reported # turn
      marked == IF isNew THEN turn ELSE mark
  IN
  /\ mark' = IF busy \/ marked <= seen THEN 0 ELSE marked
  /\ reported' = IF busy THEN reported ELSE turn
  /\ fresh' = TRUE
  /\ UNCHANGED <<busy, turn, seen, open, shown, lost>>

OpenMenu == /\ ~open /\ open' = TRUE /\ shown' = mark /\ fresh' = FALSE
            /\ UNCHANGED <<busy, turn, seen, mark, reported, lost>>
CloseMenu ==
  LET cleared == IF Clear = "all" THEN mark # 0 ELSE mark # 0 /\ mark = shown
  IN
  /\ open /\ open' = FALSE /\ fresh' = FALSE
  /\ mark' = IF cleared THEN 0 ELSE mark
  /\ seen' = IF shown # 0 /\ shown > seen THEN shown ELSE seen
  /\ lost' = (lost \/ (cleared /\ mark # shown /\ mark > seen))
  /\ UNCHANGED <<busy, turn, shown, reported>>

Next == Finish \/ Prompt \/ Visit \/ Tick \/ OpenMenu \/ CloseMenu
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 気づかれていない完了の印を、黙って消さない。
NoticeNotLost == ~lost
\* 監視した時点で、見ていない完了には必ず印がある。
UnseenIsMarked == (fresh /\ ~busy /\ seen < turn) => mark = turn
\* 見た完了と、処理中のセッションには、監視の後に印が残らない。
SeenIsCleared == (fresh /\ (busy \/ seen = turn)) => mark = 0
=============================================================================
