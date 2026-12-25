----------------------------- MODULE Placement -----------------------------
(* 画面の位置と大きさを、つないでいるディスプレイの組み合わせごとに覚える仕様。 *)
(* 実装は apps/desktop/src-tauri/src/placement.rs                             *)
(* ディスプレイを抜き差しすると、OS がウィンドウを動かす。その位置を、利用者が *)
(* 決めた位置として保存しないことと、利用者が決めた位置を失わないことを確かめる。*)
(*                                                                            *)
(* 前提: 抜き差しに伴う OS の処理は、SETTLE（1秒）より早く終わる。その間に、   *)
(* 利用者がウィンドウを動かしたり閉じたりはしない。                           *)
EXTENDS Naturals

CONSTANTS
  Settle,    \* 同じ位置がしばらく続いてから、動いたとみなすか
  Notice,    \* 抜き差しの知らせを受けて、基準を捨てるか
  Rebase     \* 知らせの SETTLE 後に、基準を取り直すか。しなければ次の監視に任せる

Sets == {"both", "single"}
Spots == 1..3
Middle == 1   \* 保存した位置がないときに開く所
None == 0
NoPlace == [set |-> "none", frame |-> None]
Steps == {"move", "see", "tell"}

VARIABLES
  conn,      \* 実際につないでいる組み合わせ
  vis,       \* アプリから見える組み合わせ
  todo,      \* 抜き差しの後に、OS がまだ終えていないこと
  due,       \* 基準の取り直しを待っているか
  frame,     \* ウィンドウの位置
  shown,     \* 画面が出ているか
  alive,     \* 閉じた後も、ウィンドウが残っているか
  saved,     \* 組み合わせごとに保存した位置
  base,      \* 基準。最後に落ち着いていた位置
  seen,      \* 前に見た位置
  old,       \* seen のまま、しばらくたったか
  picked,    \* 組み合わせごとに、利用者が決めたことのある位置（検査のための変数）
  chosen,    \* 抜き差しの後始末が済んでから、利用者が動かしたか（検査のための変数）
  astray     \* 保存した位置と違う所に開いたか（検査のための変数）

vars == <<conn, vis, todo, due, frame, shown, alive, saved, base, seen, old, picked, chosen, astray>>
Here == [set |-> vis, frame |-> frame]

Init == /\ conn = "both" /\ vis = "both" /\ todo = {} /\ due = FALSE
        /\ frame = Middle /\ picked = [s \in Sets |-> {}]
        /\ shown = FALSE /\ alive = FALSE /\ saved = [s \in Sets |-> None]
        /\ base = NoPlace /\ seen = NoPlace /\ old = FALSE
        /\ chosen = FALSE /\ astray = FALSE

\* 抜き差し。前の処理が終わらないうちに、もう一度起きることもある。
Switch == /\ conn' \in Sets \ {conn} /\ todo' = Steps /\ chosen' = FALSE
          /\ UNCHANGED <<vis, due, frame, shown, alive, saved, base, seen, old, picked, astray>>
\* OS が、ウィンドウを見える所へ動かす。動かさないこともある。
Move == /\ "move" \in todo /\ todo' = todo \ {"move"}
        /\ frame' \in Spots
        /\ UNCHANGED <<conn, vis, due, shown, alive, saved, base, seen, old, picked, chosen, astray>>
See == /\ "see" \in todo /\ todo' = todo \ {"see"} /\ vis' = conn
       /\ UNCHANGED <<conn, due, frame, shown, alive, saved, base, seen, old, picked, chosen, astray>>
Tell == /\ "tell" \in todo /\ todo' = todo \ {"tell"} /\ due' = (Notice /\ Rebase)
        /\ base' = IF Notice THEN NoPlace ELSE base
        /\ seen' = IF Notice THEN NoPlace ELSE seen
        /\ old' = (old /\ ~Notice)
        /\ UNCHANGED <<conn, vis, frame, shown, alive, saved, picked, chosen, astray>>
Again == /\ due /\ todo = {} /\ due' = FALSE /\ base' = Here
         /\ seen' = NoPlace /\ old' = FALSE
         /\ UNCHANGED <<conn, vis, todo, frame, shown, alive, saved, picked, chosen, astray>>

\* 利用者が動かすか、大きさを変える。元の位置に戻したら、動かしていないのと同じ。
Drag == /\ shown /\ todo = {} /\ ~due
        /\ frame' \in Spots \ {frame} /\ chosen' = (frame' # base.frame)
        /\ picked' = [picked EXCEPT ![conn] = @ \cup {frame'}]
        /\ UNCHANGED <<conn, vis, todo, due, shown, alive, saved, base, seen, old, astray>>

Pass == /\ todo = {} /\ ~due /\ seen # NoPlace /\ ~old /\ old' = TRUE
        /\ UNCHANGED <<conn, vis, todo, due, frame, shown, alive, saved, base, seen, picked, chosen, astray>>

\* 基準と同じ組み合わせで位置だけが違えば、利用者が動かしたとみなす。
IsMoved == base.set = vis /\ base.frame # frame
Keep == saved' = IF IsMoved THEN [saved EXCEPT ![vis] = frame] ELSE saved

\* 監視のたびに見る。
Tick == /\ shown
        /\ seen' = Here /\ old' = (old /\ seen = Here)
        /\ IF Settle => (seen = Here /\ old)
             THEN Keep /\ base' = Here
             ELSE UNCHANGED <<saved, base>>
        /\ UNCHANGED <<conn, vis, todo, due, frame, shown, alive, picked, chosen, astray>>

\* 閉じるか終了する。次は見られないので、落ち着くのを待たない。
Leave == /\ shown /\ todo = {} /\ ~due /\ Keep /\ base' = Here
         /\ shown' = FALSE /\ alive' \in BOOLEAN
         /\ seen' = NoPlace /\ old' = FALSE
         /\ UNCHANGED <<conn, vis, todo, due, frame, picked, chosen, astray>>

\* 開く。残っていたウィンドウも、保存した位置へ戻す。
Open ==
  LET place == IF saved[vis] # None THEN saved[vis] ELSE Middle
  IN /\ ~shown /\ todo = {} /\ ~due /\ shown' = TRUE /\ alive' = TRUE
     \* 閉じたときのままなら、動かさない。
     /\ frame' = IF alive /\ base = [set |-> vis, frame |-> place] THEN frame ELSE place
     /\ base' = [set |-> vis, frame |-> frame'] /\ seen' = NoPlace /\ old' = FALSE
     /\ chosen' = FALSE
     /\ astray' = (astray \/ (saved[conn] # None /\ frame' # saved[conn]))
     /\ UNCHANGED <<conn, vis, todo, due, saved, picked>>

Next == Switch \/ Move \/ See \/ Tell \/ Again \/ Drag \/ Pass \/ Tick \/ Leave \/ Open
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 保存するのは、その組み合わせのときに、利用者が決めた位置だけ。
OnlyChosen == \A s \in Sets : saved[s] \in picked[s] \cup {None}
\* 後始末が済んでから動かした位置は、閉じるか終了したときには保存されている。
NothingLost == (~shown /\ chosen) => saved[conn] = frame
\* 保存した位置があれば、必ずそこに開く。
OpensThere == ~astray
=============================================================================
