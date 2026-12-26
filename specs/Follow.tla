------------------------------- MODULE Follow -------------------------------
(* 開いているコンテキストを、伸びていく会話ログに追いつかせる手順。           *)
(* 実装は crates/capataz-service/src/context.rs と                            *)
(* apps/desktop/src/sessions/ContextPanel.tsx                                 *)
(* ログの印（大きさと更新時刻）を見て、前に読んだときと違えば読み直す。       *)
EXTENDS Naturals

CONSTANTS
  MaxRow,    \* 検査する行の数
  Mark       \* 印を取る時。"before" は読む前、"after" は読んだ後

VARIABLES
  log,       \* ログの行の数。印も、これで表す
  open,      \* 開いているか
  shown,     \* 画面に出している行の数。閉じても残す
  seen,      \* 画面に出している内容の印
  step,      \* "idle"、"reading"、"read"
  mark, got  \* 読んでいる間の、印と読んだ行の数

vars == <<log, open, shown, seen, step, mark, got>>

Init == /\ log = 1 /\ open = FALSE /\ shown = 0 /\ seen = 0
        /\ step = "idle" /\ mark = 0 /\ got = 0

Write == /\ log < MaxRow /\ log' = log + 1
         /\ UNCHANGED <<open, shown, seen, step, mark, got>>
\* 読んでいる途中でも閉じられる。読んだ内容は、開き直したときに使う。
Toggle == /\ open' = ~open
          /\ UNCHANGED <<log, shown, seen, step, mark, got>>
\* 開いている間、決まった間隔で印を見る。同じなら、中身は読まない。
Look == /\ open /\ step = "idle" /\ log # seen
        /\ step' = "reading" /\ mark' = log
        /\ UNCHANGED <<log, open, shown, seen, got>>
Read == /\ step = "reading" /\ step' = "read" /\ got' = log
        /\ UNCHANGED <<log, open, shown, seen, mark>>
Fail == /\ step = "reading" /\ step' = "idle"
        /\ UNCHANGED <<log, open, shown, seen, mark, got>>
Show == /\ step = "read" /\ step' = "idle" /\ shown' = got
        /\ seen' = (IF Mark = "before" THEN mark ELSE log)
        /\ UNCHANGED <<log, open, mark, got>>

Next == Write \/ Toggle \/ Look \/ Read \/ Fail \/ Show
Spec == Init /\ [][Next]_vars /\ WF_vars(Look) /\ SF_vars(Read) /\ WF_vars(Show)

-----------------------------------------------------------------------------
\* 印が同じなら、画面の内容はログと同じ。
SameMarkIsSame == seen = log => shown = log
\* 開いたままなら、いつかはログに追いつく。
CatchesUp == <>[]open => <>[](shown = log)
=============================================================================
