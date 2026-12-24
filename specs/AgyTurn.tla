------------------------------ MODULE AgyTurn ------------------------------
(* agy（Antigravity）の処理が終わったかの判定の仕様。                        *)
(* 実装は crates/capataz-adapters/src/agy.rs と                              *)
(* crates/capataz-service/src/monitor.rs                                     *)
(* agy は、会話ログと一覧の DB に別々に書く。ログには途中の発言も終わりと    *)
(* 同じ形で残り、DB は遅れて変わる。どの順で書かれ、いつ読んでも、処理中の   *)
(* 会話を完了にしないことを確かめる。                                        *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 応答は、処理の開始が DB に書かれるより早くは終わらない。                *)
(* - 返事の前に止めた処理は扱わない。ログに何も残らないので、DB が終わって   *)
(*   いてログが5秒変わらないことから、停止とみなす。                         *)
EXTENDS Naturals, Sequences

CONSTANTS
  MaxTurn,  \* 検査する処理の回数
  Rule      \* "both" は今の規則。"log" と "db" は、片方だけを見る規則

VARIABLES
  phase,    \* "idle"、"busy"、"background"（裏の処理の結果を待っている）
  turn,
  log,      \* ログから分かる状態。"open" か "ended"
  db,       \* DB にある状態。phase と同じ値
  queue,    \* まだ DB に書かれていない状態
  step,     \* 監視の段階。"rest"、"half"（ログだけを読んだ）、"done"
  seenLog,
  verdict,  \* "running" か "completed"
  wasIdle,  \* 監視の間に、本当に終わっていた時があるか
  quiet     \* 監視を始めてから、何も起きていないか

agy == <<phase, turn, log, db, queue>>
watch == <<step, seenLog, verdict>>
vars == <<agy, watch, wasIdle, quiet>>

Init ==
  /\ phase = "idle" /\ turn = 0 /\ log = "ended" /\ db = "idle" /\ queue = <<>>
  /\ step = "rest" /\ seenLog = "ended" /\ verdict = "completed"
  /\ wasIdle = TRUE /\ quiet = FALSE

-----------------------------------------------------------------------------
Move(next, line) ==
  /\ phase' = next /\ log' = line /\ queue' = Append(queue, next)
  /\ wasIdle' = (wasIdle \/ next = "idle") /\ quiet' = FALSE
  /\ UNCHANGED <<db, watch>>

\* 利用者が指示した。
Prompt == phase = "idle" /\ turn < MaxTurn /\ turn' = turn + 1 /\ Move("busy", "open")
\* 発言だけを書き、処理は続ける。
Speak == /\ phase = "busy" /\ queue = <<>> /\ log' = "ended" /\ quiet' = FALSE
         /\ UNCHANGED <<phase, turn, db, queue, watch, wasIdle>>
\* 発言に続けて、ツールを使う。
Work == /\ phase = "busy" /\ log' = "open" /\ quiet' = FALSE
        /\ UNCHANGED <<phase, turn, db, queue, watch, wasIdle>>
End(next) == phase = "busy" /\ queue = <<>> /\ UNCHANGED turn /\ Move(next, "ended")
\* 裏の処理が終わり、その結果を受けて再開する。次に発言するまで、ログは変わらない。
Resume == phase = "background" /\ queue = <<>> /\ UNCHANGED turn /\ Move("busy", log)
Flush == /\ queue # <<>> /\ db' = Head(queue) /\ queue' = Tail(queue) /\ quiet' = FALSE
         /\ UNCHANGED <<phase, turn, log, watch, wasIdle>>

-----------------------------------------------------------------------------
ReadLog == /\ step # "half" /\ step' = "half" /\ seenLog' = log
           /\ wasIdle' = (phase = "idle") /\ quiet' = TRUE
           /\ UNCHANGED <<agy, verdict>>
ReadDb ==
  LET byLog == seenLog = "ended"
      byDb == db = "idle"
      isDone == CASE Rule = "both" -> byLog /\ byDb
                  [] Rule = "log" -> byLog
                  [] Rule = "db" -> byDb
  IN
  /\ step = "half" /\ step' = "done"
  /\ verdict' = IF isDone THEN "completed" ELSE "running"
  /\ UNCHANGED <<agy, seenLog, wasIdle, quiet>>

Next == Prompt \/ Speak \/ Work \/ End("idle") \/ End("background") \/ Resume \/ Flush
        \/ ReadLog \/ ReadDb
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 処理中の会話を、完了として知らせない。
NoFalseCompletion == (step = "done" /\ verdict = "completed") => wasIdle
\* 書き終わった後に監視すれば、完了に気づく。
CompletionIsNoticed ==
  (step = "done" /\ quiet /\ queue = <<>> /\ phase = "idle") => verdict = "completed"
=============================================================================
