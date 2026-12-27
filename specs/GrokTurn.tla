------------------------------ MODULE GrokTurn ------------------------------
(* Grok の処理が終わったかの判定の仕様。                                      *)
(* 実装は crates/shoherd-adapters/src/grok.rs                                 *)
(* 処理の始まりと終わりは events.jsonl に、指示の文とサブエージェントは       *)
(* updates.jsonl に書かれる。応答を終えた後でも、裏のサブエージェントが       *)
(* 終わると、Grok は自分で次の処理を始める。どの順で書かれ、いつ読んでも、    *)
(* 処理中の会話を完了にしないことを確かめる。                                 *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 監視は、events.jsonl、updates.jsonl の順に読む。                         *)
(* - サブエージェントを始めたことは、応答を終えるより先に書かれる。           *)
(* - 応答とサブエージェントの両方が終わってから、次の処理が始まるまでは、     *)
(*   5秒より短い。                                                            *)
EXTENDS Naturals

CONSTANTS
  MaxTurn,  \* 検査する処理の回数
  Rule      \* "both" は今の規則。"no-lag" と "no-ahead" は、片方を省いた規則

VARIABLES
  phase,    \* "idle"、"busy"、"background"（サブエージェントだけが動いている）、
            \* "waking"（サブエージェントが終わり、次の処理を始めるところ）
  turn,     \* events.jsonl にある、処理の始まりの数
  told,     \* updates.jsonl にある、指示の文の数
  child,    \* 裏のサブエージェント。"none"、"open"、"done"、
            \* "given"（結果を受けて次の処理を始めたが、updates.jsonl からは分からない）
  recent,   \* 最後の記録から、まだ5秒たっていないか
  step,     \* 監視の段階。"rest"、"half"（events.jsonl だけを読んだ）、"done"
  seenOpen, seenTurn,
  verdict,  \* "running" か "completed"
  wasIdle,  \* 監視の間に、本当に終わっていた時があるか
  quiet     \* 監視を始めてから、何も起きていないか

grok == <<phase, turn, told, child, recent>>
watch == <<step, seenOpen, seenTurn, verdict>>
vars == <<grok, watch, wasIdle, quiet>>

Init ==
  /\ phase = "idle" /\ turn = 0 /\ told = 0 /\ child = "none" /\ recent = FALSE
  /\ step = "rest" /\ seenOpen = FALSE /\ seenTurn = 0 /\ verdict = "completed"
  /\ wasIdle = TRUE /\ quiet = FALSE

-----------------------------------------------------------------------------
Act(next) == /\ phase' = next /\ wasIdle' = (wasIdle \/ next = "idle")
             /\ quiet' = FALSE /\ UNCHANGED watch

\* 利用者が指示した。または、サブエージェントが終わって自分で再開した。
Start == /\ phase # "busy" /\ turn < MaxTurn /\ turn' = turn + 1
         /\ child' = (IF child = "done" THEN "given" ELSE child)
         /\ Act("busy") /\ UNCHANGED <<told, recent>>
\* 指示の文は、処理の始まりより遅れて書かれる。書かれた時刻から、どの結果を受けたかが分かる。
Tell == /\ told < turn /\ told' = turn /\ recent' = TRUE
        /\ child' = (IF child = "given" THEN "none" ELSE child)
        /\ Act(phase) /\ UNCHANGED turn
Spawn == /\ phase = "busy" /\ told = turn /\ child = "none" /\ child' = "open"
         /\ recent' = TRUE /\ Act("busy") /\ UNCHANGED <<turn, told>>
\* 応答の途中で結果が出ていても、Grok は応答を終えてから次の処理を始める。
End == /\ phase = "busy" /\ told = turn /\ recent' = TRUE
       /\ Act(CASE child = "open" -> "background" [] child = "done" -> "waking"
                 [] OTHER -> "idle")
       /\ UNCHANGED <<turn, told, child>>
Finish == /\ child = "open" /\ child' = "done"
          /\ recent' = TRUE /\ UNCHANGED <<turn, told>>
          /\ Act(IF phase = "background" THEN "waking" ELSE phase)
\* 次の処理を始めない設定では、そのまま終わる。
GiveUp == /\ phase = "waking" /\ Act("idle") /\ UNCHANGED <<turn, told, child, recent>>
\* 経った時間は、読み始める前の時刻から数える。読んでいる間には過ぎない。
FiveSeconds == /\ recent /\ phase # "waking" /\ told = turn /\ recent' = FALSE
               /\ step # "half"
               /\ quiet' = FALSE
               /\ UNCHANGED <<phase, turn, told, child, watch, wasIdle>>

-----------------------------------------------------------------------------
ReadEvents == /\ step # "half" /\ step' = "half"
              /\ seenOpen' = (phase = "busy") /\ seenTurn' = turn
              /\ wasIdle' = (phase = "idle") /\ quiet' = TRUE
              /\ UNCHANGED <<grok, verdict>>
ReadUpdates ==
  LET isHeld == child = "open" \/ (Rule # "no-lag" /\ child # "none" /\ recent)
      isAhead == Rule # "no-ahead" /\ told > seenTurn /\ recent
  IN
  /\ step = "half" /\ step' = "done"
  /\ verdict' = IF seenOpen \/ isHeld \/ isAhead THEN "running" ELSE "completed"
  /\ UNCHANGED <<grok, seenOpen, seenTurn, wasIdle, quiet>>

Next == Start \/ Tell \/ Spawn \/ End \/ Finish \/ GiveUp \/ FiveSeconds
        \/ ReadEvents \/ ReadUpdates
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 処理中の会話を、完了として知らせない。
NoFalseCompletion == (step = "done" /\ verdict = "completed") => wasIdle
\* 書き終わって5秒たった後に監視すれば、完了に気づく。
CompletionIsNoticed ==
  (step = "done" /\ quiet /\ phase = "idle" /\ told = turn /\ ~recent)
    => verdict = "completed"
=============================================================================
