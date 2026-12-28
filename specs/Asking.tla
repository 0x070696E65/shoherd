------------------------------- MODULE Asking -------------------------------
(* 許可や質問の答えを待っていることの通知。実装は                            *)
(* crates/shoherd-core/src/alerts.rs の asked。                              *)
(* 監視は一定の間隔でしか見ないので、答えた直後に次の求めが来ると、          *)
(* 待っていなかった間を見落とす。それでも求めごとに1回だけ知らせる。         *)
EXTENDS Naturals

CONSTANTS
  MaxAsk,    \* 検査する求めの回数
  MaxTime,   \* 検査する時間
  Grace,     \* すぐに答えた求めを知らせないための時間
  Rule,      \* 求めの見分け方。"since" は始まった時刻、"status" は前回の状態だけ
  Wait       \* "grace" は少し待ってから知らせ、"now" は見つけたらすぐ知らせる

VARIABLES
  now,
  ask,       \* 何回目の求めか
  since,     \* 今の求めが始まった時刻。0 は待っていない
  started,   \* 最初の監視（基準）が済んだか
  told,      \* 監視が最後に知らせたか、基準として覚えた求めの始まり
  was,       \* 前回の監視で、待っていて、知らせ終えていたか
  sent,      \* 求めごとの通知の回数
  hasty,     \* すぐに知らせてしまったことがあるか
  base,      \* 基準のときに待っていた求め
  ticked     \* 直前の操作が監視か

vars == <<now, ask, since, started, told, was, sent, hasty, base, ticked>>
Asks == 1..MaxAsk

Init == /\ now = 1 /\ ask = 0 /\ since = 0 /\ started = FALSE /\ told = 0 /\ was = FALSE
        /\ sent = [a \in Asks |-> 0] /\ hasty = FALSE /\ base = 0 /\ ticked = FALSE

Pass == /\ now < MaxTime /\ now' = now + 1 /\ ticked' = FALSE
        /\ UNCHANGED <<ask, since, started, told, was, sent, hasty, base>>
\* 同じ時刻に2つの求めは始まらない。
Ask == /\ since = 0 /\ ask < MaxAsk /\ ask' = ask + 1 /\ since' = now /\ ticked' = FALSE
       /\ UNCHANGED <<now, started, told, was, sent, hasty, base>>
Answer == /\ since # 0 /\ since < now /\ since' = 0 /\ ticked' = FALSE
          /\ UNCHANGED <<now, ask, started, told, was, sent, hasty, base>>

Tick ==
  LET isNew == IF Rule = "since" THEN told # since ELSE ~was
      isDue == Wait = "now" \/ now - since >= Grace
      sends == started /\ since # 0 /\ isNew /\ isDue
      settles == since # 0 /\ (sends \/ ~started \/ ~isNew)
  IN
  /\ sent' = IF sends THEN [sent EXCEPT ![ask] = @ + 1] ELSE sent
  /\ hasty' = (hasty \/ (sends /\ now - since < Grace))
  /\ told' = IF settles THEN since ELSE 0
  /\ was' = settles
  /\ base' = IF ~started /\ since # 0 THEN ask ELSE base
  /\ started' = TRUE /\ ticked' = TRUE
  /\ UNCHANGED <<now, ask, since>>

Next == Pass \/ Ask \/ Answer \/ Tick
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 1つの求めは、1回しか知らせない。
AskedAtMostOnce == \A a \in Asks : sent[a] <= 1
\* 監視した時点で待ち続けていれば、必ず知らせている。
AskNotMissed ==
  (ticked /\ since # 0 /\ now - since >= Grace /\ ask # base) => sent[ask] = 1
\* すぐに答えた求めは知らせない。
NeverHasty == ~hasty
\* 起動したときに待っていたものは知らせない。
BaseIsSilent == base # 0 => sent[base] = 0
=============================================================================
