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
  Copied,    \* ほかの会話から写した終わりの扱い。"ignore" は数えず、"count" は数える
  Muted,     \* 終了の処理中の扱い。"keep" は前回のまま、"forget" は一覧から外す
  Paused,    \* 監視を止めたときの警告の時刻。"keep" は覚えておき、"forget" は忘れる
  Appears    \* 初めて見るセッションの、前からの警告。"quiet" は知らせず、"warn" は知らせる

VARIABLES
  status,    \* セッションの状態
  turn,      \* 何回目の処理か
  copied,    \* 1回目の処理が、分岐したときにほかの会話から写したものか
  excluded,  \* 監視対象外か
  muted,     \* 「プロセスを終了する」の処理中か
  paused,    \* 監視を止めているか
  shown,     \* 一覧に出ているか。監視するツールやアプリ、期間の設定で変わる
  known,     \* 前回の監視で、このセッションを見たか
  fresh,     \* 前回の監視の後に、ログが書かれたか
  stale,     \* 一覧に出る前から、警告の状態だったか
  now,
  started,   \* 最初の監視（基準）が済んだか
  seenEnd,   \* 監視が最後に見た、終わった処理
  wasBusy,   \* 前回の監視で処理中だったか
  active,    \* 前回の監視で警告の状態だったか
  sentAt,    \* 最後に警告したと覚えている時刻。0 はまだ
  warnedAt,  \* 最後に警告した、本当の時刻
  done,      \* 処理ごとの完了の通知の回数
  excused,   \* 通知しなくてもよい処理（基準より前か、対象外にした前後で終わった）
  silent,    \* 通知してはいけない処理（基準か対象外のときに、監視が終わりを見た）
  tooSoon,   \* 間隔をあけずに警告したことがあるか
  nagged,    \* 一覧に出る前からの警告を、出たときに知らせたことがあるか
  ticked     \* 直前の操作が監視か

view == <<shown, known, fresh, stale, nagged>>
vars == <<status, turn, copied, excluded, muted, paused, now, started, seenEnd, wasBusy,
          active, sentAt, warnedAt, done, excused, silent, tooSoon, ticked, view>>

Turns == 1..MaxTurn
Busy == {"running", "stalled"}

\* 写した会話は、監視の途中に、終わった形で現れる。
HasEnd == status = "completed" /\ ~(copied /\ turn = 1 /\ Copied = "ignore")

Init ==
  /\ copied \in BOOLEAN /\ started = copied
  /\ status = IF copied THEN "completed" ELSE "running"
  /\ turn = 1 /\ excluded = FALSE /\ now = 1
  /\ seenEnd = 0 /\ wasBusy = FALSE /\ active = FALSE
  /\ sentAt = 0 /\ warnedAt = 0 /\ done = [t \in Turns |-> 0]
  /\ excused = (IF copied THEN {1} ELSE {}) /\ silent = excused
  /\ tooSoon = FALSE /\ ticked = FALSE
  /\ muted = FALSE /\ paused = FALSE
  /\ shown = TRUE /\ known = FALSE /\ fresh = TRUE /\ stale = FALSE /\ nagged = FALSE

Change(next) ==
  /\ status' = next
  /\ ticked' = FALSE
  /\ UNCHANGED <<excluded, muted, paused, now, started, seenEnd, wasBusy, active,
                 sentAt, warnedAt, done, silent, tooSoon, shown, known, nagged>>
\* ログに書かれる変化。応答がなくなるのは、何も書かれないこと。
Write(next) == Change(next) /\ fresh' = TRUE /\ stale' = FALSE

Begin == /\ status \notin Busy /\ turn < MaxTurn
         /\ turn' = turn + 1 /\ UNCHANGED excused /\ Write("running")
Stall == status = "running" /\ UNCHANGED <<turn, excused, fresh, stale>> /\ Change("stalled")
Move == status = "stalled" /\ UNCHANGED <<turn, excused>> /\ Write("running")
Stop == status \in Busy /\ UNCHANGED <<turn, excused>> /\ Write("stopped")
Finish ==
  /\ status \in Busy
  /\ excused' = IF started /\ shown /\ ~excluded THEN excused ELSE excused \cup {turn}
  /\ UNCHANGED turn
  /\ Write("completed")

\* 監視の間に対象外を切り替えたときは、通知してもしなくてもよい。
Toggle ==
  /\ excluded' = ~excluded
  /\ excused' = IF status = "completed" THEN excused \cup {turn} ELSE excused
  /\ ticked' = FALSE /\ stale' = FALSE
  /\ UNCHANGED <<status, turn, muted, paused, now, started, seenEnd, wasBusy, active,
                 sentAt, warnedAt, done, silent, tooSoon, shown, known, fresh, nagged>>

\* 監視するツールやアプリ、期間の設定を変えて、一覧から外れたか、戻った。
Show ==
  /\ shown' = ~shown /\ ticked' = FALSE
  /\ excused' = IF status = "completed" THEN excused \cup {turn} ELSE excused
  /\ UNCHANGED <<status, turn, excluded, muted, paused, now, started, seenEnd, wasBusy, active,
                 sentAt, warnedAt, done, silent, tooSoon, known, fresh, stale, nagged>>

Terminating ==
  /\ muted' = ~muted /\ ticked' = FALSE
  /\ UNCHANGED <<status, turn, excluded, paused, now, started, seenEnd, wasBusy, active,
                 sentAt, warnedAt, done, excused, silent, tooSoon, view>>

\* 監視を止めている間の確認。止めたとき、起動したとき、利用者が操作したときに1回だけ
\* 一覧を作り直す。見つけたことは知らせず、再開した後の最初の監視を基準にする。
Look ==
  /\ started' = FALSE /\ seenEnd' = 0 /\ wasBusy' = FALSE /\ active' = FALSE
  /\ sentAt' = IF Paused = "keep" THEN sentAt ELSE 0
  /\ LET unreported == IF status = "completed" /\ done[turn] = 0 THEN {turn} ELSE {}
     IN silent' = silent \cup unreported /\ excused' = excused \cup unreported
  /\ ticked' = FALSE /\ known' = FALSE
  /\ UNCHANGED <<status, turn, excluded, muted, warnedAt, done, tooSoon, shown, fresh, stale, nagged>>
Pause == ~paused /\ paused' = TRUE /\ UNCHANGED now /\ Look
PausedLook == paused /\ now < MaxTime /\ now' = now + 1 /\ UNCHANGED paused /\ Look
Resume == /\ paused /\ paused' = FALSE /\ ticked' = FALSE
          /\ UNCHANGED <<status, turn, excluded, muted, now, started, seenEnd, wasBusy,
                         active, sentAt, warnedAt, done, excused, silent, tooSoon, view>>

\* 一覧にない間の監視。このセッションのことは忘れる。
HiddenTick ==
  /\ ~shown /\ ~paused /\ now < MaxTime /\ now' = now + 1
  /\ known' = FALSE /\ seenEnd' = 0 /\ wasBusy' = FALSE /\ active' = FALSE
  /\ fresh' = FALSE /\ stale' = (status = "stalled")
  /\ silent' = IF status = "completed" /\ done[turn] = 0 THEN silent \cup {turn} ELSE silent
  /\ started' = TRUE /\ ticked' = FALSE
  /\ UNCHANGED <<status, turn, excluded, muted, paused, sentAt, warnedAt, done, excused,
                 tooSoon, shown, nagged>>

\* 終了の処理中は何も知らせない。初めて見る処理は、そのときの状態を基準にする。
MutedTick ==
  /\ muted /\ shown /\ ~paused /\ now < MaxTime /\ now' = now + 1
  /\ IF Muted = "keep"
     THEN /\ seenEnd' = IF known \/ ~HasEnd THEN seenEnd ELSE turn
          /\ active' = IF known THEN active ELSE status = "stalled" /\ ~excluded
          /\ known' = TRUE /\ UNCHANGED wasBusy
     ELSE seenEnd' = 0 /\ wasBusy' = FALSE /\ active' = FALSE /\ known' = FALSE
  /\ LET base == IF ~known /\ status = "completed" /\ done[turn] = 0 THEN {turn} ELSE {}
     IN silent' = silent \cup base /\ excused' = excused \cup base
  /\ started' = TRUE /\ ticked' = FALSE /\ fresh' = FALSE
  /\ UNCHANGED <<status, turn, excluded, muted, paused, sentAt, warnedAt, done, tooSoon,
                 shown, stale, nagged>>

Tick ==
  LET isNewEnd == HasEnd /\
                  CASE Rule = "status" -> wasBusy
                    [] Rule = "end" /\ known -> seenEnd # turn
                    \* 初めて見るものは、前回の監視の後に終わったものだけを数える。
                    [] OTHER -> fresh
      warns == status = "stalled" /\ ~excluded
      sends == started /\ warns /\ ~active /\
               (known \/ fresh \/ Appears = "warn") /\
               (sentAt = 0 \/ now - sentAt >= Quiet)
  IN
  /\ ~muted /\ shown /\ ~paused /\ now < MaxTime
  /\ now' = now + 1
  /\ done' = IF started /\ ~excluded /\ isNewEnd
             THEN [done EXCEPT ![turn] = @ + 1] ELSE done
  /\ seenEnd' = IF HasEnd THEN turn ELSE seenEnd
  /\ wasBusy' = (status \in Busy /\ ~excluded)
  /\ active' = warns
  /\ sentAt' = IF sends THEN now ELSE sentAt
  /\ warnedAt' = IF sends THEN now ELSE warnedAt
  /\ tooSoon' = (tooSoon \/ (sends /\ warnedAt # 0 /\ now - warnedAt < Quiet))
  /\ nagged' = (nagged \/ (sends /\ stale))
  /\ started' = TRUE /\ known' = TRUE /\ fresh' = FALSE
  /\ ticked' = TRUE
  /\ silent' = IF (~started \/ excluded) /\ status = "completed" /\ done[turn] = 0
               THEN silent \cup {turn} ELSE silent
  /\ UNCHANGED <<status, turn, excluded, muted, paused, excused, shown, stale>>

Next == /\ UNCHANGED copied
        /\ \/ Begin \/ Stall \/ Move \/ Stop \/ Finish \/ Toggle \/ Terminating
           \/ Pause \/ PausedLook \/ Resume \/ Show \/ HiddenTick \/ MutedTick \/ Tick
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
\* 一覧に戻しただけで、前からの警告をまとめて知らせない。
AppearsQuietly == ~nagged
=============================================================================
