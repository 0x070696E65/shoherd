------------------------------- MODULE Unread -------------------------------
(* 一覧の行に付ける「未確認」の緑の点の仕様。                              *)
(* 実装は crates/capataz-service/src/unread.rs                               *)
(* T3 Code のスレッド1つについて調べる。ほかのアプリは、見たスレッドの記録が *)
(* 要らない分だけ簡単になる。                                                *)
EXTENDS Naturals

CONSTANTS
  MaxTurn,   \* 検査する処理の回数
  Keeps,     \* 確認済みの記録の残し方。"age" は古くなるまで、"listed" は一覧にある間だけ
  Rule       \* 点を消す条件。"both" は終わった後に手前に出たことと見た記録、
             \* "record" は見た記録だけ、"now" は監視した時点で手前にあることと見た記録

VARIABLES
  busy,      \* 処理中か
  turn,      \* 何回目の処理か
  front,     \* T3 Code が手前にあるか
  thread,    \* T3 Code が、このスレッドを開いているか
  fronted,   \* 終わった後に T3 Code が手前にあった、最後の処理
  visited,   \* T3 Code が「見た」と付けた、最後の処理
  recorded,  \* そのうち DB に届いたもの。少し遅れる
  saw,       \* 利用者が本当に結果を見た、最後の処理
  seen,      \* 確認済みにした、最後の処理
  fresh      \* 直前の操作が監視か

vars == <<busy, turn, front, thread, fronted, visited, recorded, saw, seen, fresh>>

Init == /\ busy = TRUE /\ turn = 1 /\ front = FALSE /\ thread \in BOOLEAN
        /\ fronted = 0 /\ visited = 0 /\ recorded = 0 /\ saw = 0 /\ seen = 0
        /\ fresh = FALSE

\* 結果が出ているときに、手前にあるか（f）と、スレッドを開いているか（t）が変わった。
\* 開いたままのスレッドには、手前になくても「見た」と付く。
Show(isDone, f, t) ==
  /\ fronted' = IF isDone /\ f THEN turn ELSE fronted
  /\ visited' = IF isDone /\ t THEN turn ELSE visited
  /\ saw' = IF isDone /\ f /\ t THEN turn ELSE saw

Finish == /\ busy /\ busy' = FALSE /\ Show(TRUE, front, thread) /\ fresh' = FALSE
          /\ UNCHANGED <<turn, front, thread, recorded, seen>>
Prompt == /\ ~busy /\ turn < MaxTurn /\ busy' = TRUE /\ turn' = turn + 1 /\ fresh' = FALSE
          /\ UNCHANGED <<front, thread, fronted, visited, recorded, saw, seen>>
Raise == /\ ~front /\ front' = TRUE /\ Show(~busy, TRUE, thread) /\ fresh' = FALSE
         /\ UNCHANGED <<busy, turn, thread, recorded, seen>>
Leave == /\ front /\ front' = FALSE /\ fresh' = FALSE
         /\ UNCHANGED <<busy, turn, thread, fronted, visited, recorded, saw, seen>>
Switch == /\ front /\ thread' = ~thread /\ Show(~busy, TRUE, ~thread) /\ fresh' = FALSE
          /\ UNCHANGED <<busy, turn, front, recorded, seen>>
Record == /\ recorded # visited /\ recorded' = visited /\ fresh' = FALSE
          /\ UNCHANGED <<busy, turn, front, thread, fronted, visited, saw, seen>>
\* Capataz の行かメニューから開いた。
Open == /\ ~busy /\ saw' = turn /\ seen' = turn /\ fresh' = FALSE
        /\ UNCHANGED <<busy, turn, front, thread, fronted, visited, recorded>>

\* 設定を変えて一覧から外れている間に、ほかのセッションが確認済みになり、記録が整理された。
Tidy == /\ seen' = (IF Keeps = "age" THEN seen ELSE 0) /\ fresh' = FALSE
        /\ UNCHANGED <<busy, turn, front, thread, fronted, visited, recorded, saw>>

Tick ==
  LET isRecorded == recorded = turn
      isSeen == CASE Rule = "both"   -> isRecorded /\ fronted = turn
                  [] Rule = "record" -> isRecorded
                  [] Rule = "now"    -> isRecorded /\ front
  IN
  /\ seen' = IF ~busy /\ isSeen THEN turn ELSE seen
  /\ fresh' = TRUE
  /\ UNCHANGED <<busy, turn, front, thread, fronted, visited, recorded, saw>>

Next == Finish \/ Prompt \/ Raise \/ Leave \/ Switch \/ Record \/ Open \/ Tidy \/ Tick
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 見ていない完了の点を消さない。
UnseenStaysMarked == (~busy /\ seen = turn) => saw = turn
\* 見た完了は、記録が届いた後の監視で点が消える。そのときに手前になくてもよい。
SeenIsCleared == (fresh /\ ~busy /\ saw = turn /\ recorded = visited) => seen = turn
\* 確認した完了に、点が戻らない。
SeenStaysSeen == [][(seen = turn /\ turn' = turn) => seen' = turn]_vars
=============================================================================
