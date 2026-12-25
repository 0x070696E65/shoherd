----------------------------- MODULE ManualOrder -----------------------------
(* 並び替え「手動」の順番の仕様。                                          *)
(* 実装は apps/desktop/src/sessions/view.ts の arrangeManual                 *)
(* 画面は開いている間だけ監視の結果を見る。見ていない間に動いて終わることも、 *)
(* 設定の変更や除外で一覧から一時的に消えることもある。                      *)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
  Sessions,
  MaxRun,    \* 1つのセッションが動く回数
  Rule       \* "stored" は動いたものの順番を書き換える。
             \* "lifted" は稼働中だけを上に見せ、順番は書き換えない。
             \* "status" は見えた状態の変化だけで動かす。
             \* "forget" は一覧から消えたものの順番を忘れる。

VARIABLES
  busy,      \* 稼働中か
  run,       \* 何回動いたか。最終更新にあたる
  listed,    \* 一覧にあるか
  order,     \* 覚えている順番
  mark,      \* 最後に見たときの状態。0 は稼働中、それ以外は終わったときの run
  view,      \* 画面に見せている順番
  prev,      \* その前に見せていた順番
  ran,       \* 最後に見てから、少しでも動いていたもの
  held,      \* 最後に見たときから、ずっと稼働中のもの
  look       \* 直前の操作が画面の更新なら、そのときの ran と held。違えば空の記録

vars == <<busy, run, listed, order, mark, view, prev, ran, held, look>>

Orders == {o \in [1..Cardinality(Sessions) -> Sessions] :
             \A i, j \in DOMAIN o : o[i] = o[j] => i = j}
At(o, s) == CHOOSE i \in DOMAIN o : o[i] = s
Above(o, x, y) == At(o, x) < At(o, y)
None == [fresh |-> FALSE, ran |-> {}, held |-> {}]

Init == /\ busy = [s \in Sessions |-> FALSE]
        /\ run = [s \in Sessions |-> 1]
        /\ listed = Sessions
        /\ order \in Orders /\ view = order /\ prev = order
        /\ mark = [s \in Sessions |-> 1]
        /\ ran = {} /\ held = {} /\ look = None

Start(s) == /\ ~busy[s] /\ run[s] < MaxRun
            /\ busy' = [busy EXCEPT ![s] = TRUE]
            /\ run' = [run EXCEPT ![s] = @ + 1]
            /\ ran' = ran \cup {s} /\ look' = None
            /\ UNCHANGED <<listed, order, mark, view, prev, held>>
Finish(s) == /\ busy[s] /\ busy' = [busy EXCEPT ![s] = FALSE]
             /\ held' = held \ {s} /\ look' = None
             /\ UNCHANGED <<run, listed, order, mark, view, prev, ran>>
Toggle(s) == /\ listed' = IF s \in listed THEN listed \ {s} ELSE listed \cup {s}
             /\ look' = None
             /\ UNCHANGED <<busy, run, order, mark, view, prev, ran, held>>

Now(s) == IF busy[s] THEN 0 ELSE run[s]
Moved(s) ==
  CASE Rule = "lifted" -> FALSE
    [] Rule = "status" -> (mark[s] = 0) # busy[s]
    [] OTHER           -> mark[s] # Now(s)
Rank(s) ==
  IF s \notin listed THEN 3
  ELSE IF busy[s] THEN (IF Moved(s) THEN 0 ELSE 1)
  ELSE (IF Moved(s) THEN 2 ELSE 3)

\* 動いたものどうしは新しい順に並べるが、どの順でも条件を満たすので、ここでは決めない。
Arranged(new) ==
  \A x, y \in Sessions : x # y =>
    /\ Rank(x) < Rank(y) => Above(new, x, y)
    /\ (Rank(x) = Rank(y) /\ Rank(x) \in {1, 3}) => (Above(new, x, y) <=> Above(order, x, y))

Look ==
  /\ \E new \in Orders :
       /\ Arranged(new) /\ view' = new
       /\ order' = IF Rule = "lifted" THEN order ELSE new
  /\ mark' = [s \in Sessions |->
       IF s \in listed THEN Now(s)
       ELSE IF Rule = "forget" THEN MaxRun + 1 ELSE mark[s]]
  /\ prev' = view
  /\ look' = [fresh |-> TRUE, ran |-> ran, held |-> held]
  /\ ran' = (ran \ listed) \cup {s \in Sessions : busy[s]}
  /\ held' = (held \ listed) \cup {s \in listed : busy[s]}
  /\ UNCHANGED <<busy, run, listed>>

\* 長押しで1つを動かす。画面が知っている状態で、稼働中のものを上に保つ。
Drag(s) ==
  /\ s \in listed
  /\ \E new \in Orders :
       /\ \A x, y \in Sessions \ {s} : x # y => (Above(new, x, y) <=> Above(view, x, y))
       /\ \A x, y \in listed : (mark[x] = 0 /\ mark[y] # 0) => Above(new, x, y)
       /\ order' = new /\ view' = new
  /\ look' = None
  /\ UNCHANGED <<busy, run, listed, mark, prev, ran, held>>

Next == \/ Look
        \/ \E s \in Sessions : Start(s) \/ Finish(s) \/ Toggle(s) \/ Drag(s)
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
Shown(s) == look.fresh /\ s \in listed

\* 稼働中のものは、いつも終わったものより上にある。
BusyOnTop ==
  \A x, y \in Sessions : (Shown(x) /\ Shown(y) /\ busy[x] /\ ~busy[y]) => Above(view, x, y)

\* 動いて終わったものは、その間に動いていないものより上に残る。見ていない間に終わっても同じ。
FinishedStaysUp ==
  \A x, y \in Sessions :
    (/\ Shown(x) /\ Shown(y) /\ ~busy[x] /\ ~busy[y]
     /\ x \in look.ran /\ y \notin look.ran) => Above(view, x, y)

\* 動いていないものどうし、稼働中のままのものどうしは、順番が変わらない。
OthersKeepOrder ==
  \A x, y \in Sessions :
    (/\ x # y /\ Shown(x) /\ Shown(y)
     /\ \/ {x, y} \cap look.ran = {}
        \/ {x, y} \subseteq look.held) => (Above(view, x, y) <=> Above(prev, x, y))
=============================================================================
