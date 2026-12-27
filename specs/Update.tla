------------------------------- MODULE Update -------------------------------
(* アプリが新しい版を調べ、利用者が頼んだときに入れ替えるときの仕様。        *)
(* 実装は crates/shoherd-service/src/update.rs                               *)
(* 調べている間にも、利用者は更新を頼んだり、設定をオフにしたりできる。どの  *)
(* 順で起きても、頼まれた版だけを、頼まれたときだけ入れることを確かめる。    *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 版は番号で表し、大きいほど新しい。                                      *)
(* - 改ざんされたものは、ダウンロードの失敗と同じに扱う（署名で見分ける）。  *)
(* - 失敗はいつか止む。                                                      *)
EXTENDS Naturals

CONSTANTS
  Versions,   \* 配布元に並ぶ版の番号
  Failures,   \* 通信や入れ替えが失敗する回数の上限
  Toggles,    \* 設定を切り替える回数の上限
  Asks,       \* "setting" は今の規則。"always" は、設定を見ずに調べる規則
  Takes,      \* "offered" は今の規則。"latest" は、最後に調べた版を入れる規則
  Applies,    \* "idle" は今の規則。"always" は、入れている間に届いた答えも画面に出す規則
  Keeps       \* "offer" は今の規則。"nothing" は、入れるのに失敗したら版を忘れる規則

VARIABLES
  server,     \* 配布元の版
  running,    \* 動いている版
  disk,       \* ディスクにある版
  on,         \* 自動で調べる設定
  offer,      \* 画面に出している版。なければ 0
  latest,     \* 最後に調べて分かった版
  checking,   \* "no"、"auto"、"asked"
  installing, \* 入れている版。なければ 0
  clicked,    \* 利用者が「更新して再起動」を押したときに見えていた版。なければ 0
  secret,     \* 設定がオフの間に、頼まれずに調べ始めたか
  told,       \* 押した後に、入れ替わらずに終わったことを知らせたか
  failures, toggles

vars == <<server, running, disk, on, offer, latest, checking, installing, clicked,
          secret, told, failures, toggles>>

Init ==
  /\ server = 1 /\ running = 1 /\ disk = 1
  /\ on = TRUE /\ offer = 0 /\ latest = 0 /\ checking = "no"
  /\ installing = 0 /\ clicked = 0 /\ secret = FALSE /\ told = FALSE
  /\ failures = 0 /\ toggles = 0

-----------------------------------------------------------------------------
\* 外で起きること
Publish ==
  /\ \E v \in Versions: v > server /\ server' = v
  /\ UNCHANGED <<running, disk, on, offer, latest, checking, installing, clicked,
                 secret, told, failures, toggles>>
Toggle ==
  /\ toggles < Toggles /\ toggles' = toggles + 1 /\ on' = ~on
  /\ UNCHANGED <<server, running, disk, offer, latest, checking, installing, clicked,
                 secret, told, failures>>
\* 押すと、見えている版を入れ始める。入れている間は押せない。
Click ==
  /\ offer # 0 /\ installing = 0 /\ disk = running
  /\ clicked' = offer /\ installing' = offer /\ told' = FALSE
  /\ UNCHANGED <<server, running, disk, on, offer, latest, checking, secret, failures, toggles>>
\* 更新の途中でも、アプリは終えられる。次に開くと、ディスクにある版が動く。
Reopen ==
  /\ installing # 0 \/ disk # running
  /\ running' = disk /\ offer' = 0 /\ latest' = 0 /\ checking' = "no"
  /\ installing' = 0 /\ clicked' = 0 /\ told' = FALSE
  /\ UNCHANGED <<server, disk, on, secret, failures, toggles>>

-----------------------------------------------------------------------------
\* アプリ
StartAuto ==
  /\ checking = "no" /\ (Asks = "setting" => on)
  /\ checking' = "auto" /\ secret' = (secret \/ ~on)
  /\ UNCHANGED <<server, running, disk, on, offer, latest, installing, clicked,
                 told, failures, toggles>>
StartAsked ==
  /\ checking = "no" /\ checking' = "asked"
  /\ UNCHANGED <<server, running, disk, on, offer, latest, installing, clicked,
                 secret, told, failures, toggles>>
Learn ==
  /\ checking # "no" /\ checking' = "no"
  /\ latest' = (IF server > running THEN server ELSE 0)
  /\ offer' = IF Applies = "always" \/ installing = 0 THEN latest' ELSE offer
  /\ UNCHANGED <<server, running, disk, on, installing, clicked, secret, told, failures, toggles>>
CannotLearn ==
  /\ checking # "no" /\ checking' = "no"
  /\ failures < Failures /\ failures' = failures + 1
  /\ UNCHANGED <<server, running, disk, on, offer, latest, installing, clicked,
                 secret, told, toggles>>
Install ==
  /\ installing # 0 /\ disk = running
  /\ disk' = (IF Takes = "latest" /\ latest # 0 THEN latest ELSE installing)
  /\ UNCHANGED <<server, running, on, offer, latest, checking, installing, clicked,
                 secret, told, failures, toggles>>
CannotInstall ==
  /\ installing # 0 /\ disk = running
  /\ failures < Failures /\ failures' = failures + 1
  /\ installing' = 0 /\ told' = TRUE
  /\ offer' = IF Keeps = "offer" THEN offer ELSE 0
  /\ UNCHANGED <<server, running, disk, on, latest, checking, clicked, secret, toggles>>
\* 入れ終えたら、頼み直されなくても再起動する。
Restart ==
  /\ disk # running /\ Reopen

Next ==
  \/ Publish \/ Toggle \/ Click \/ Reopen
  \/ StartAuto \/ StartAsked \/ Learn \/ CannotLearn \/ Install \/ CannotInstall
Spec == Init /\ [][Next]_vars
             /\ WF_vars(StartAuto) /\ SF_vars(Learn) /\ SF_vars(Install) /\ WF_vars(Restart)

-----------------------------------------------------------------------------
\* 設定がオフなら、頼まれない限り通信しない。
Quiet == ~secret
\* 頼まれていないものは入れない。入れるのは、押したときに見えていた版だけ。
OnlyAsked == disk # running => disk = clicked
NeverOlder == [][running' >= running /\ disk' >= disk]_vars
\* 入れている間に、画面の版が変わらない。
Steady == installing # 0 => offer = installing
\* 失敗しても、もう一度押せる。
Retry == [][(installing # 0 /\ installing' = 0 /\ told') => offer' # 0]_vars
\* 押したら、入れ替わるか、できなかったと知らせる。
AlwaysEnds == (installing # 0) ~> (installing = 0)
\* 自動で調べていれば、新しい版はいつか画面に出る。
Found == (on /\ server > running) ~> (offer # 0 \/ ~on \/ running = server)
=============================================================================
