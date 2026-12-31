----------------------------- MODULE TrayMotion ----------------------------
(* メニューバーの動く絵の、動かし始めと止め方の仕様。                        *)
(* 実装は apps/desktop/src-tauri/src/ の tray_overlay.rs（macOS）と           *)
(* tray_motion.rs（Linux）                                                   *)
(* 止めるときは、止まった絵と同じ姿勢になるまで待ってから外す。待つ間に      *)
(* また動かすことになっても、前の待ちが、動いている絵を外さないことを        *)
(* 確かめる。                                                                *)
EXTENDS Naturals

CONSTANTS
  Poses,     \* 1回りの姿勢の数。0 が止まった絵と同じ
  MaxWaits,  \* 検査する、重なった待ちの数
  Stop,      \* 止め方。"still" は止まった絵の姿勢まで待つ、"now" はすぐに外す
  Resume     \* また動かすときの前の待ち。"cancel" は取り消す、"keep" は残す

VARIABLES
  wanted,    \* 動かしたいか
  mode,      \* "off" は止まった絵、"moving" は動いている、"ending" は止まるのを待つ
  pose,
  waits,     \* 外すのを待っているタイマーの数
  jumped     \* 途中の姿勢から、止まった絵に跳んだことがあるか

vars == <<wanted, mode, pose, waits, jumped>>

Init == wanted = FALSE /\ mode = "off" /\ pose = 0 /\ waits = 0 /\ jumped = FALSE

Start == /\ ~wanted /\ wanted' = TRUE /\ mode' = "moving"
         /\ waits' = IF Resume = "cancel" THEN 0 ELSE waits
         /\ UNCHANGED <<pose, jumped>>

End ==
  /\ wanted /\ wanted' = FALSE
  /\ IF Stop = "now"
     THEN /\ mode' = "off" /\ pose' = 0 /\ jumped' = (jumped \/ pose # 0)
          /\ UNCHANGED waits
     ELSE /\ waits < MaxWaits /\ mode' = "ending" /\ waits' = waits + 1
          /\ UNCHANGED <<pose, jumped>>

\* 待ちは、止まった絵と同じ姿勢になったときに終わる。
Move == /\ mode # "off" /\ ~(waits > 0 /\ pose = 0)
        /\ pose' = (pose + 1) % Poses
        /\ UNCHANGED <<wanted, mode, waits, jumped>>
Remove == /\ waits > 0 /\ pose = 0 /\ waits' = waits - 1 /\ mode' = "off"
          /\ UNCHANGED <<wanted, pose, jumped>>

Next == Start \/ End \/ Move \/ Remove
Spec == Init /\ [][Next]_vars /\ WF_vars(Move) /\ WF_vars(Remove)

-----------------------------------------------------------------------------
\* 動かしたい間は、動いている。
WantedMoves == wanted => mode = "moving"
\* 途中の姿勢から、止まった絵に跳ばない。
NoJump == ~jumped
\* 動かさなくてよくなったら、いつかは止まる。
Settles == ~wanted ~> (wanted \/ mode = "off")
=============================================================================
