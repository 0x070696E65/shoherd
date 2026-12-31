----------------------------- MODULE CodexMatch -----------------------------
(* Codex の CLI のプロセスと会話の対応の仕様。                                *)
(* 実装は crates/shoherd-service/src/codex_cli.rs                             *)
(* 会話を動かしているプロセスは、会話ログを開いたままにする。古い版のように   *)
(* 開いていなければ、起動時刻、会話の作成時刻、引数の会話 ID、最後の書き込み  *)
(* の時刻から決め、迷えば諦める。                                             *)
(* 新しい版では、画面とは別の共有サーバーが会話を動かす。画面を終了しても     *)
(* 会話は止まらないので、サーバーが開いている会話は、画面と対応させない。     *)
(* 全プロセスが同じ作業ディレクトリにいる、いちばん紛らわしい場合を調べる。   *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 同じ会話を、動いている2つのプロセスで開かない。                          *)
(* - 監視中に起動したプロセスは、終わる前に1度は一覧に入る。                  *)
(* - 監視を始める前に終わったプロセスは、残っているプロセスの起動の直後に     *)
(*   会話を作っていない。                                                     *)
(* - 前の会話のログは、最後に書いたものを最後に閉じる。                       *)
EXTENDS Naturals, FiniteSets, TLC

CONSTANTS
  Procs, Sessions, None,
  MaxTime,
  Modes, \* 会話ログを開くもの。"none" は誰も開かない、"own" は画面、"server" は共有サーバー
  Rule   \* "owners" は今の規則。"place" は、候補が1つなら対応させる以前の規則。
         \* "screen" は、サーバーが動かす会話も画面と対応させる以前の規則

VARIABLES
  now, alive,
  start,    \* 起動時刻。0 はまだ
  cur,      \* 今開いている会話
  opened,   \* これまでに開いた会話
  hint,     \* 引数にある会話 ID
  wrote,    \* 最後に書き込んだ会話
  created,  \* 会話の作成時刻。0 はまだ
  lastIo,   \* 最後の書き込み。0 はまだログがない
  mode,     \* そのプロセスの版
  held,     \* プロセスが開いている会話ログ
  served,   \* 共有サーバーが開いている会話ログ
  since,    \* 途切れずに監視している期間の始まり。0 はまだ
  known,    \* 監視の一覧に入ったことのあるプロセス
  seenAt,   \* 最後に動いているのを見た時刻
  goneAt    \* 終わったと気付いた時刻。0 はまだ

files == <<mode, held, served>>
real == <<now, alive, start, cur, opened, hint, wrote, created, lastIo, files>>
watch == <<since, known, seenAt, goneAt>>
vars == <<real, watch>>

Init ==
  /\ now = 1
  /\ alive = [p \in Procs |-> FALSE] /\ start = [p \in Procs |-> 0]
  /\ cur = [p \in Procs |-> None] /\ opened = [p \in Procs |-> {}]
  /\ hint = [p \in Procs |-> None] /\ wrote = [p \in Procs |-> None]
  /\ created = [s \in Sessions |-> 0] /\ lastIo = [s \in Sessions |-> 0]
  /\ mode \in [Procs -> Modes] /\ held = [p \in Procs |-> {}] /\ served = {}
  /\ since = 0 /\ known = {}
  /\ seenAt = [p \in Procs |-> 0] /\ goneAt = [p \in Procs |-> 0]

-----------------------------------------------------------------------------
\* 監視が使える情報だけで決める
Live == {p \in Procs : alive[p]}
Window(p) == {start[p], start[p] + 1}
Holders(s) == {p \in Live : s \in held[p]}
Hinted(s) == {p \in Live : hint[p] = s}
\* その会話を作れたプロセス。終わったものも含む。
Creators(s) ==
  {p \in Live \cup known : start[p] <= created[s] /\ (goneAt[p] = 0 \/ created[s] <= goneAt[p])}
Owners(s) == IF Holders(s) # {} THEN Holders(s)
             ELSE IF Hinted(s) # {} THEN Hinted(s) \cup (Creators(s) \cap Live)
             ELSE Creators(s)
\* 一覧に入る前に終わったプロセスが作った会話かもしれなければ、信用しない。
Trusted(p, s) == \/ s \in held[p]
                 \/ hint[p] = s
                 \/ since # 0 /\ created[s] > since
                 \/ created[s] \in Window(p)
\* 終わったプロセスが、動いていたときに書いたもの。
Past(s) == \E q \in known \ Live : Owners(s) = {q} /\ lastIo[s] < seenAt[q]
Touched(p) == {s \in Sessions : lastIo[s] # 0 /\ lastIo[s] >= start[p] /\ ~Past(s)}

Match(p, s) ==
  /\ alive[p] /\ s \in Touched(p)
  /\ Rule = "owners" => s \notin served
  /\ IF Rule # "place"
     THEN \/ held[p] = {s} /\ Holders(s) = {p}
          \/ /\ \A o \in Touched(p) : \E q \in Live : Owners(o) = {q} /\ Trusted(q, o)
             /\ Owners(s) = {p}
             /\ \A o \in Touched(p) \ {s} : Owners(o) = {p} => lastIo[o] < lastIo[s]
     ELSE Live = {p} /\ {o \in Sessions : lastIo[o] # 0 /\ lastIo[o] >= start[p]} = {s}

Observe ==
  /\ since' = IF since = 0 THEN now ELSE since
  /\ known' = known \cup Live
  /\ seenAt' = [p \in Procs |-> IF alive[p] THEN now ELSE seenAt[p]]
  /\ goneAt' = [p \in Procs |-> IF p \in known \ Live /\ goneAt[p] = 0 THEN now ELSE goneAt[p]]
  /\ UNCHANGED real

-----------------------------------------------------------------------------
\* 外で起きること
Open(p, s) == cur' = [cur EXCEPT ![p] = s] /\ opened' = [opened EXCEPT ![p] = @ \cup {s}]
Free(s) == \A q \in Live : s \notin opened[q]

Start(p) == /\ start[p] = 0 /\ now < MaxTime /\ now' = now + 1
            /\ start' = [start EXCEPT ![p] = now + 1]
            /\ alive' = [alive EXCEPT ![p] = TRUE]
Launch(p, s) ==
  /\ Start(p) /\ created[s] = 0 /\ Open(p, s)
  /\ created' = [created EXCEPT ![s] = now + 1]
  /\ UNCHANGED <<hint, wrote, lastIo, files, watch>>
\* ID を付けて再開するか、一覧から選んで再開する。
Resume(p, s, byId) ==
  /\ Start(p) /\ lastIo[s] # 0 /\ Free(s) /\ Open(p, s)
  /\ hint' = IF byId THEN [hint EXCEPT ![p] = s] ELSE hint
  /\ UNCHANGED <<wrote, created, lastIo, files, watch>>
New(p, s) ==
  /\ alive[p] /\ created[s] = 0 /\ Open(p, s)
  /\ created' = [created EXCEPT ![s] = now]
  /\ UNCHANGED <<now, alive, start, hint, wrote, lastIo, files, watch>>
Pick(p, s) ==
  /\ alive[p] /\ lastIo[s] # 0 /\ Free(s) /\ Open(p, s)
  /\ UNCHANGED <<now, alive, start, hint, wrote, created, lastIo, files, watch>>
Write(p) ==
  /\ alive[p]
  /\ lastIo' = [lastIo EXCEPT ![cur[p]] = now]
  /\ wrote' = [wrote EXCEPT ![p] = cur[p]]
  /\ held' = IF mode[p] = "own" THEN [held EXCEPT ![p] = @ \cup {cur[p]}] ELSE held
  /\ served' = IF mode[p] = "server" THEN served \cup {cur[p]} ELSE served
  /\ UNCHANGED <<now, alive, start, cur, opened, hint, created, mode, watch>>
\* 前の会話のログは、会話を移ってもしばらく開いたままのことがある。
Close(p, s) ==
  /\ s \in held[p] /\ s # cur[p] /\ (s # wrote[p] \/ held[p] = {s})
  /\ held' = [held EXCEPT ![p] = @ \ {s}]
  /\ UNCHANGED <<now, alive, start, cur, opened, hint, wrote, created, lastIo, mode, served, watch>>
Exit(p) ==
  /\ alive[p] /\ alive' = [alive EXCEPT ![p] = FALSE]
  /\ \/ p \in known
     \/ since = 0 /\ \A q \in Live \ {p}, s \in opened[p] : created[s] \notin Window(q)
  /\ held' = [held EXCEPT ![p] = {}]
  /\ UNCHANGED <<now, start, cur, opened, hint, wrote, created, lastIo, mode, served, watch>>
Tick ==
  /\ now < MaxTime /\ now' = now + 1
  /\ UNCHANGED <<alive, start, cur, opened, hint, wrote, created, lastIo, files, watch>>

Next ==
  \/ Tick \/ Observe
  \/ \E p \in Procs :
       \/ Write(p) \/ Exit(p)
       \/ \E s \in Sessions : \/ Launch(p, s) \/ New(p, s) \/ Pick(p, s) \/ Close(p, s)
                              \/ \E byId \in BOOLEAN : Resume(p, s, byId)
Spec == Init /\ [][Next]_vars
Symmetry == Permutations(Sessions) \cup Permutations(Procs)

-----------------------------------------------------------------------------
\* 対応させたプロセスは、最後にその会話を書いている（まだ何も書いていなければ、開いている）。
\* 違えば、別の会話を動かしているプロセスを終了してしまう。
OnlyTheRealProcess ==
  \A p \in Procs, s \in Sessions :
    Match(p, s) => (wrote[p] = s \/ (wrote[p] = None /\ cur[p] = s))
\* サーバーが動かしている会話を、画面のプロセスのものにしない。終了しても、会話は止まらない。
NeverTheScreen == \A p \in Procs, s \in served : ~Match(p, s)
=============================================================================
