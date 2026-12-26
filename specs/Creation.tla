------------------------------ MODULE Creation ------------------------------
(* 効果音とアイコンを AI に頼む欄の仕様。書いた文をなくさないことを調べる。   *)
(* 実装は apps/desktop/src/settings/creation.ts                               *)
EXTENDS Naturals

CONSTANTS
  MaxText,   \* 検査する文の数
  Returns    \* 失敗した文の戻し方。"empty" は入力欄が空のときだけ戻し、書きかけなら枠に残す。
             \* "always" はいつも入力欄に戻す、"never" は戻さない

VARIABLES
  field,     \* 入力欄の文。0 は空
  sent,      \* 頼んでいる文。0 は頼んでいない
  failed,    \* 枠に残した、失敗した文
  made,      \* できた案の、もとの文
  written    \* 書いた文の数

vars == <<field, sent, failed, made, written>>
None == 0

Init == /\ field = None /\ sent = None /\ failed = None /\ made = None
        /\ written = 0

Write == /\ field = None /\ written < MaxText
         /\ written' = written + 1 /\ field' = written + 1
         /\ UNCHANGED <<sent, failed, made>>
Erase == /\ field # None /\ field' = None
         /\ UNCHANGED <<sent, failed, made, written>>
\* 1つずつ頼む。頼んでいる間も、次の文は書ける。枠に残した文は、次を頼むと片付ける。
Send == /\ field # None /\ sent = None
        /\ sent' = field /\ field' = None /\ failed' = None
        /\ UNCHANGED <<made, written>>
Succeed == /\ sent # None /\ made' = sent /\ sent' = None
           /\ UNCHANGED <<field, failed, written>>
Fail ==
  LET back == CASE Returns = "empty"  -> field = None
                [] Returns = "always" -> TRUE
                [] Returns = "never"  -> FALSE
  IN
  /\ sent # None /\ sent' = None
  /\ field' = IF back THEN sent ELSE field
  /\ failed' = IF Returns = "empty" /\ ~back THEN sent ELSE None
  /\ UNCHANGED <<made, written>>

Next == Write \/ Erase \/ Send \/ Succeed \/ Fail
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 失敗しても、頼んだ文は入力欄か枠に残る。
SentIsKept == [][Fail => sent \in {field', failed'}]_vars
\* 頼んでいる間に書いた文は、結果が返っても変わらない。
DraftIsKept == [][(Succeed \/ Fail) /\ field # None => field' = field]_vars
\* 失敗しても、前にできた案は残る。
MadeIsKept == [][Fail => made' = made]_vars
\* 同じ文を、入力欄と枠の両方には出さない。
ShownOnce == /\ field # None => field \notin {sent, failed}
             /\ sent # None => failed = None
=============================================================================
