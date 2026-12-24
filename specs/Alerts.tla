------------------------------- MODULE Alerts -------------------------------
(* 通知の仕様。実装は crates/capataz-core/src/alerts.rs                      *)
(* 監視は一定の間隔でしか状態を見ないため、その間に何度状態が変わっても      *)
(* 条件が守られることを確かめる。                                            *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  MaxTurn,   \* 検査する処理の回数
  MaxTime,   \* 検査する監視の回数
  Quiet,     \* 同じ警告を繰り返さない間隔
  Rule,      \* 完了の見分け方。"end" は終わった処理ごと、"status" は前回の状態だけ
  Muted      \* 終了の処理中の扱い。"keep" は前回のまま、"forget" は一覧から外す

VARIABLES
  status,    \* セッションの状態
  turn,      \* 何回目の処理か
  excluded,  \* 監視対象外か
  muted,     \* 「プロセスを終了する」の処理中か
  now,
  started,   \* 最初の監視（基準）が済んだか
  seenEnd,   \* 監視が最後に見た、終わった処理
  wasBusy,   \* 前回の監視で処理中だったか
  active,    \* 前回の監視で警告の状態だったか
  sentAt,    \* 最後に警告した時刻。0 はまだ
  done,      \* 処理ごとの完了の通知の回数
  excused,   \* 通知しなくてもよい処理（基準より前か、対象外にした前後で終わった）
  silent,    \* 通知してはいけない処理（基準か対象外のときに、監視が終わりを見た）
  tooSoon,   \* 間隔をあけずに警告したことがあるか
  ticked     \* 直前の操作が監視か

vars == <<status, turn, excluded, muted, now, started, seenEnd, wasBusy, active,
          sentAt, done, excused, silent, tooSoon, ticked>>

Turns == 1..MaxTurn
Busy == {"running", "stalled"}

Init ==
  /\ status = "running" /\ turn = 1 /\ excluded = FALSE /\ now = 1
  /\ started = FALSE /\ seenEnd = 0 /\ wasBusy = FALSE /\ active = FALSE
  /\ sentAt = 0 /\ done = [t \in Turns |-> 0]
  /\ excused = {} /\ silent = {}
  /\ tooSoon = FALSE /\ ticked = FALSE /\ muted = FALSE

Change(next) ==
  /\ status' = next
  /\ ticked' = FALSE
  /\ UNCHANGED <<excluded, muted, now, started, seenEnd, wasBusy, active, sentAt,
                 done, silent, tooSoon>>

Begin == /\ status \notin Busy /\ turn < MaxTurn
         /\ turn' = turn + 1 /\ UNCHANGED excused /\ Change("running")
Stall == status = "running" /\ UNCHANGED <<turn, excused>> /\ Change("stalled")
Move == status = "stalled" /\ UNCHANGED <<turn, excused>> /\ Change("running")
Stop == status \in Busy /\ UNCHANGED <<turn, excused>> /\ Change("stopped")
Finish ==
  /\ status \in Busy
  /\ excused' = IF started /\ ~excluded THEN excused ELSE excused \cup {turn}
  /\ UNCHANGED turn
  /\ Change("completed")

\* 監視の間に対象外を切り替えたときは、通知してもしなくてもよい。
Toggle ==
  /\ excluded' = ~excluded
  /\ excused' = IF status = "completed" THEN excused \cup {turn} ELSE excused
  /\ ticked' = FALSE
  /\ UNCHANGED <<status, turn, muted, now, started, seenEnd, wasBusy, active, sentAt,
                 done, silent, tooSoon>>

Terminating ==
  /\ muted' = ~muted /\ ticked' = FALSE
  /\ UNCHANGED <<status, turn, excluded, now, started, seenEnd, wasBusy, active,
                 sentAt, done, excused, silent, tooSoon>>

\* 終了の処理中は何も知らせない。初めて見る処理は、そのときの状態を基準にする。
MutedTick ==
  /\ muted /\ now < MaxTime /\ now' = now + 1
  /\ IF Muted = "keep"
     THEN /\ seenEnd' = IF started \/ status # "completed" THEN seenEnd ELSE turn
          /\ UNCHANGED <<wasBusy, active>>
     ELSE seenEnd' = 0 /\ wasBusy' = FALSE /\ active' = FALSE
  /\ silent' = IF ~started /\ status = "completed" /\ done[turn] = 0
               THEN silent \cup {turn} ELSE silent
  /\ started' = TRUE /\ ticked' = FALSE
  /\ UNCHANGED <<status, turn, excluded, muted, sentAt, done, excused, tooSoon>>

Tick ==
  LET isNewEnd == status = "completed" /\
                  IF Rule = "end" THEN seenEnd # turn ELSE wasBusy
      warns == status = "stalled" /\ ~excluded
      sends == started /\ warns /\ ~active /\
               (sentAt = 0 \/ now - sentAt >= Quiet)
  IN
  /\ ~muted /\ now < MaxTime
  /\ now' = now + 1
  /\ done' = IF started /\ ~excluded /\ isNewEnd
             THEN [done EXCEPT ![turn] = @ + 1] ELSE done
  /\ seenEnd' = IF status = "completed" THEN turn ELSE seenEnd
  /\ wasBusy' = (status \in Busy /\ ~excluded)
  /\ active' = warns
  /\ sentAt' = IF sends THEN now ELSE sentAt
  /\ tooSoon' = (tooSoon \/ (sends /\ sentAt # 0 /\ now - sentAt < Quiet))
  /\ started' = TRUE
  /\ ticked' = TRUE
  /\ silent' = IF (~started \/ excluded) /\ status = "completed" /\ done[turn] = 0
               THEN silent \cup {turn} ELSE silent
  /\ UNCHANGED <<status, turn, excluded, muted, excused>>

Next == Begin \/ Stall \/ Move \/ Stop \/ Finish \/ Toggle \/ Terminating \/ MutedTick \/ Tick
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 1回の処理の完了は、1回しか通知しない。
CompletedAtMostOnce == \A t \in Turns : done[t] <= 1
\* 監視した時点で完了していれば、必ず通知している。
CompletionNotMissed ==
  (ticked /\ status = "completed" /\ ~excluded /\ turn \notin excused)
    => done[turn] = 1
\* 基準か対象外のときに終わっていたものは、後からも通知しない。
SilentStaysSilent == \A t \in silent : done[t] = 0
\* 同じ警告は、間隔をあけるまで繰り返さない。
WarningsAreSpaced == ~tooSoon
=============================================================================
