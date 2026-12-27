------------------------------- MODULE Follow -------------------------------
(* 開いているコンテキストを、伸びていく会話の記録に追いつかせる手順。         *)
(* 実装は crates/shoherd-service/src/context.rs と                            *)
(* apps/desktop/src/sessions/ContextPanel.tsx                                 *)
(* 記録の印（大きさと更新時刻）を見て、前に読んだときと違えば読み直す。       *)
(* agy と Grok は、1つの会話を別々に書き換わるファイルに分けて残す。          *)
EXTENDS Naturals

CONSTANTS
  Files,     \* 1つの会話の記録を分けて置くファイル
  Marked,    \* 印に含めるファイル
  MaxRow,    \* 検査する行の数
  Mark       \* 印を取る時。"before" は読む前、"after" は読んだ後

VARIABLES
  log,       \* ファイルごとの行の数。印も、これで表す
  open,      \* 開いているか
  shown,     \* 画面に出している行の数。閉じても残す
  seen,      \* 画面に出している内容の印
  step,      \* "idle"、"reading"、"read"
  left,      \* まだ読んでいないファイル。1つずつ読む
  mark, got  \* 読んでいる間の、印と読んだ行の数

vars == <<log, open, shown, seen, step, left, mark, got>>

None == [file \in Files |-> 0]
MarkOf(rows) == [file \in Marked |-> rows[file]]

Init == /\ log = [file \in Files |-> 1] /\ open = FALSE
        /\ shown = None /\ seen = MarkOf(None)
        /\ step = "idle" /\ left = {} /\ mark = MarkOf(None) /\ got = None

Write == \E file \in Files :
           /\ log[file] < MaxRow /\ log' = [log EXCEPT ![file] = @ + 1]
           /\ UNCHANGED <<open, shown, seen, step, left, mark, got>>
\* 読んでいる途中でも閉じられる。読んだ内容は、開き直したときに使う。
Toggle == /\ open' = ~open
          /\ UNCHANGED <<log, shown, seen, step, left, mark, got>>
\* 開いている間、決まった間隔で印を見る。同じなら、中身は読まない。
Look == /\ open /\ step = "idle" /\ MarkOf(log) # seen
        /\ step' = "reading" /\ left' = Files /\ mark' = MarkOf(log)
        /\ UNCHANGED <<log, open, shown, seen, got>>
Read == \E file \in left :
          /\ step = "reading" /\ left' = left \ {file}
          /\ got' = [got EXCEPT ![file] = log[file]]
          /\ step' = (IF left = {file} THEN "read" ELSE "reading")
          /\ UNCHANGED <<log, open, shown, seen, mark>>
Fail == /\ step = "reading" /\ step' = "idle" /\ left' = {}
        /\ UNCHANGED <<log, open, shown, seen, mark, got>>
Show == /\ step = "read" /\ step' = "idle" /\ shown' = got
        /\ seen' = (IF Mark = "before" THEN mark ELSE MarkOf(log))
        /\ UNCHANGED <<log, open, left, mark, got>>

\* 途中で読めなくなることはあっても、いつかは最後まで読める。
Finish == Read /\ step' = "read"

Next == Write \/ Toggle \/ Look \/ Read \/ Fail \/ Show
Spec == Init /\ [][Next]_vars /\ WF_vars(Look) /\ WF_vars(Show)
        /\ SF_vars(Read) /\ SF_vars(Finish)

-----------------------------------------------------------------------------
\* 印が同じなら、画面の内容は記録と同じ。
SameMarkIsSame == seen = MarkOf(log) => shown = log
\* 開いたままなら、いつかは記録に追いつく。
CatchesUp == <>[]open => <>[](shown = log)
=============================================================================
