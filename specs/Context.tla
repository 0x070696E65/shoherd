------------------------------- MODULE Context -------------------------------
(* Claude Code の会話ログから、今エージェントに送られている行を選ぶ規則。      *)
(* 実装は crates/shoherd-adapters/src/context/claude.rs                       *)
(* ログは追記だけで、行は親の行を指す。指示をやり直すと、古い枝も残る。        *)
(* ツールを同時に呼んだ返答は、同じ ID の行に分かれ、結果はそれぞれの行に付く。  *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
  MaxRow,    \* 検査する行の数
  Rule       \* "kin" は枝をたどり、同じ返答の行と、その結果と、付いた文も拾う。
             \* "branch" は枝だけ、"all" は圧縮の後のすべて

VARIABLES
  rows,      \* 書かれた行。kind、parent（0 はなし）、reply（同じ返答の番号）、keep（圧縮で残した行）
  head,      \* 次の行がつながる行
  waiting,   \* 結果を待っている呼び出し
  real,      \* 本当に送られている行
  known      \* やり直した後に、まだ何も書いていない間は FALSE。ログからは分からない

vars == <<rows, head, waiting, real, known>>

Row(kind, parent, reply, keep) == [kind |-> kind, parent |-> parent, reply |-> reply, keep |-> keep]
Size == Len(rows)
Room(count) == Size + count <= MaxRow
Max(set) == CHOOSE one \in set : \A other \in set : other <= one
Boundaries == {row \in 1..Size : rows[row].kind = "boundary"}
Start == IF Boundaries = {} THEN 0 ELSE Max(Boundaries)
Recent == Start + 1 .. Size

Init == rows = <<>> /\ head = 0 /\ waiting = {} /\ real = {} /\ known = TRUE

Prompt == /\ Room(1) /\ waiting = {}
          /\ rows' = Append(rows, Row("prompt", head, 0, {}))
          /\ head' = Size + 1 /\ real' = real \cup {Size + 1} /\ known' = TRUE
          /\ UNCHANGED waiting
\* 1回の返答で、ツールを1つか2つ呼ぶ。
Reply(count) ==
  /\ Room(count) /\ waiting = {} /\ head # 0 /\ known
  /\ rows' = rows \o [n \in 1..count |->
       Row("call", IF n = 1 THEN head ELSE Size + n - 1, Size + 1, {})]
  /\ waiting' = Size + 1 .. Size + count
  /\ head' = Size + count /\ real' = real \cup (Size + 1 .. Size + count)
  /\ UNCHANGED known
\* 結果は、終わった順に書かれる。次の行は、最後に書かれた結果につながる。
Result(call) ==
  /\ Room(1) /\ call \in waiting
  /\ rows' = Append(rows, Row("result", call, 0, {}))
  /\ waiting' = waiting \ {call}
  /\ head' = Size + 1 /\ real' = real \cup {Size + 1}
  /\ UNCHANGED known
\* リマインダーなど。待っている間は、呼び出しに付く。
Note == /\ Room(1) /\ head # 0 /\ known
        /\ \E parent \in IF waiting = {} THEN {head} ELSE waiting :
             rows' = Append(rows, Row("note", parent, 0, {}))
        /\ head' = (IF waiting = {} THEN Size + 1 ELSE head)
        /\ real' = real \cup {Size + 1}
        /\ UNCHANGED <<waiting, known>>
\* 前の指示まで戻って、書き直す。圧縮より前へは戻らないものとする。
Rewind == /\ waiting = {}
          /\ \E row \in real \cap Recent :
               /\ rows[row].kind = "prompt"
               /\ head' = rows[row].parent
               /\ real' = {one \in real : one < row}
          /\ known' = FALSE
          /\ UNCHANGED <<rows, waiting>>
\* 要約に置き換える。直前の行は、そのまま残すことがある。
Compact == /\ Room(2) /\ waiting = {} /\ real # {} /\ known
           /\ \E keep \in {{}, {Max(real)}} :
                /\ rows' = rows \o <<Row("boundary", 0, 0, keep), Row("summary", Size + 1, 0, {})>>
                /\ real' = keep \cup {Size + 2}
           /\ head' = Size + 2
           /\ UNCHANGED <<waiting, known>>

Next == Prompt \/ Reply(1) \/ Reply(2) \/ (\E call \in waiting : Result(call))
        \/ Note \/ Rewind \/ Compact
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
Leaf == Max({row \in Recent : rows[row].kind # "note"})

RECURSIVE Up(_)
Up(row) == IF row \notin Recent THEN {} ELSE {row} \cup Up(rows[row].parent)
\* 付いた文には、さらに別の文が付くことがある。
RECURSIVE WithNotes(_)
WithNotes(set) ==
  LET more == {row \in Recent \ set : rows[row].kind = "note" /\ rows[row].parent \in set}
  IN IF more = {} THEN set ELSE WithNotes(set \cup more)

Found ==
  LET branch == Up(Leaf)
      calls == {row \in Recent : /\ rows[row].kind = "call"
                                 /\ \E one \in branch : /\ rows[one].kind = "call"
                                                        /\ rows[one].reply = rows[row].reply}
      results == {row \in Recent : rows[row].kind = "result" /\ rows[row].parent \in calls}
      kept == IF Start = 0 THEN {} ELSE rows[Start].keep
      chosen == CASE Rule = "kin"    -> WithNotes(branch \cup calls \cup results)
                  [] Rule = "branch" -> branch
                  [] Rule = "all"    -> Recent
  IN chosen \cup kept

\* 送られている行を、余りも不足もなく選ぶ。
FindsWhatIsSent == (known /\ Size > 0) => Found = real
=============================================================================
