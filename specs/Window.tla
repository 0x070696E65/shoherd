------------------------------ MODULE Window ------------------------------
(* 画面を閉じた後にメモリを手放し、次に開くときに作り直す仕様。               *)
(* 実装は apps/desktop/src-tauri/src/window.rs                                *)
(* ウィンドウは、壊すよう頼んでから実際になくなるまでに間がある。開く、       *)
(* 閉じる、頼みごと、片付けがどの順で起きても、開けば必ず画面が出て、         *)
(* Rust からの知らせが画面に届くことを確かめる。                              *)
EXTENDS Naturals

CONSTANTS
  MaxSent,   \* 検査する知らせの数
  Recheck,   \* 壊す直前に、閉じたままで頼みごともないことを確かめ直すか
  Remember   \* なくなる途中に開かれたら覚えておき、なくなった後で作り直すか

VARIABLES
  page,      \* "none" | "loading" | "ready" | "dying"（壊すよう頼んだ後）
  shown,     \* 画面が出ているか
  wanted,    \* なくなる途中に開かれたか
  wish,      \* 利用者が最後にしたこと。"open" | "closed"
  calls,     \* 画面から受けて、まだ答えていない頼みごと。"none" | "plain" | "made"（作ってもらうもの）
  unseen,    \* 作ってもらったものが、閉じている間にできたか。開けば見られる
  due,       \* 監視のスレッドが、片付けてよいと判断したか
  sent,      \* Rust から画面への知らせの数
  held,      \* 渡せる画面がなく、Rust 側に残っている数
  inbox,     \* 画面に渡したが、React がまだ読んでいない数
  cut        \* 使っている画面を壊したことがあるか

vars == <<page, shown, wanted, wish, calls, unseen, due, sent, held, inbox, cut>>
Alive == page \in {"loading", "ready"}
Unused == ~shown /\ calls = "none" /\ ~unseen

Init == /\ page = "none" /\ shown = FALSE /\ wanted = FALSE /\ wish = "closed"
        /\ calls = "none" /\ unseen = FALSE /\ due = FALSE /\ sent = 0 /\ held = 0 /\ inbox = 0
        /\ cut = FALSE

\* メニューの「設定」などで開き、行き先を知らせる。
Open ==
  /\ sent < MaxSent /\ sent' = sent + 1 /\ wish' = "open" /\ unseen' = FALSE
  /\ CASE Alive -> /\ shown' = TRUE /\ inbox' = inbox + 1
                   /\ UNCHANGED <<page, wanted, held>>
       [] page = "none" -> /\ page' = "loading" /\ shown' = TRUE
                           /\ inbox' = held + 1 /\ held' = 0
                           /\ UNCHANGED wanted
       [] page = "dying" -> /\ wanted' = Remember /\ held' = held + 1
                            /\ UNCHANGED <<page, shown, inbox>>
  /\ UNCHANGED <<calls, due, cut>>

\* 閉じるボタン。トレイに残すので、隠すだけ。
Close == /\ shown /\ shown' = FALSE /\ wish' = "closed"
         /\ UNCHANGED <<page, wanted, calls, unseen, due, sent, held, inbox, cut>>

\* React が動き始め、届いていた知らせを読む。その後に届いたものはすぐに読む。
Read == /\ Alive /\ (page = "loading" \/ inbox > 0)
        /\ page' = "ready" /\ inbox' = 0
        /\ UNCHANGED <<shown, wanted, wish, calls, unseen, due, sent, held, cut>>

\* 画面からの頼みごと。閉じた後も、答えを待っていることがある。
Ask == /\ page = "ready" /\ shown /\ calls = "none" /\ calls' \in {"plain", "made"}
       /\ UNCHANGED <<page, shown, wanted, wish, unseen, due, sent, held, inbox, cut>>
Answer == /\ calls # "none" /\ calls' = "none"
          /\ unseen' = (unseen \/ (calls = "made" /\ ~shown))
          /\ UNCHANGED <<page, shown, wanted, wish, due, sent, held, inbox, cut>>

\* 監視のスレッドが、閉じてから時間がたったのを見つけ、メインスレッドに頼む。
Decide == /\ Alive /\ Unused /\ ~due /\ due' = TRUE
          /\ UNCHANGED <<page, shown, wanted, wish, calls, unseen, sent, held, inbox, cut>>
Release ==
  LET go == Alive /\ (Recheck => Unused) IN
  /\ due /\ due' = FALSE
  /\ page' = IF go THEN "dying" ELSE page
  /\ shown' = IF go THEN FALSE ELSE shown
  /\ inbox' = IF go THEN 0 ELSE inbox
  /\ cut' = (cut \/ (go /\ ~Unused))
  /\ UNCHANGED <<wanted, wish, calls, unseen, sent, held>>
\* OS がウィンドウをなくし終えた。
Gone == /\ page = "dying" /\ wanted' = FALSE
        /\ page' = IF wanted THEN "loading" ELSE "none"
        /\ shown' = wanted
        /\ inbox' = IF wanted THEN held ELSE 0
        /\ held' = IF wanted THEN 0 ELSE held
        /\ UNCHANGED <<wish, calls, unseen, due, sent, cut>>

Next == Open \/ Close \/ Read \/ Ask \/ Answer \/ Decide \/ Release \/ Gone
Spec == Init /\ [][Next]_vars /\ WF_vars(Read) /\ WF_vars(Release) /\ WF_vars(Gone)

-----------------------------------------------------------------------------
\* 出ている画面、答えを待っている画面、作ってもらったものをまだ見せていない画面は壊さない。
NeverCut == ~cut
\* 画面が出ているなら、中身もある。
ShownIsAlive == shown => Alive
\* 開けば、閉じない限り画面が出て、知らせもすべて届く。
OpenShows == (wish = "open") ~> (shown \/ wish = "closed")
MailArrives == (wish = "open") ~> ((shown /\ held = 0 /\ inbox = 0) \/ wish = "closed")
=============================================================================
