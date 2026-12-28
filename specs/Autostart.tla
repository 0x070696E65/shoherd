----------------------------- MODULE Autostart -----------------------------
(* ログイン時の自動起動を、始めからオンにする仕様。利用者が選んだ後は、変えないことを調べる。 *)
(* 実装は crates/shoherd-service/src/startup.rs                                              *)

CONSTANTS
  Records    \* 決めたことを残すとき。"both" は自動でオンにしたときと、利用者が選んだとき。
             \* "launch" は自動でオンにしたときだけ、"never" は残さない

VARIABLES
  on,        \* ログイン時に起動するか
  decided,   \* 決めたことを残してあるか
  placed,    \* 「アプリケーション」フォルダにあるか。ほかの場所は、後でなくなるかもしれない
  choice     \* 利用者が最後に選んだもの。"none" はまだ選んでいない

vars == <<on, decided, placed, choice>>

Init == on = FALSE /\ decided = FALSE /\ placed \in BOOLEAN /\ choice = "none"

Move == placed' = ~placed /\ UNCHANGED <<on, decided, choice>>

\* オンにした後で、決めたことを残せないこともある。そのときは、次の起動でもう一度オンにする。
Launch ==
  /\ IF placed /\ ~decided
     THEN on' = TRUE /\ decided' \in IF Records = "never" THEN {FALSE} ELSE BOOLEAN
     ELSE UNCHANGED <<on, decided>>
  /\ UNCHANGED <<placed, choice>>

\* 決めたことを残せなければ、変えずにエラーを出す。
Choose(value) ==
  /\ on' = value /\ choice' = IF value THEN "on" ELSE "off"
  /\ decided' = IF Records = "both" THEN TRUE ELSE decided
  /\ UNCHANGED placed

Next == Move \/ Launch \/ Choose(TRUE) \/ Choose(FALSE)
Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* 利用者が選んだものは、起動し直しても、場所を移しても変わらない。
ChoiceIsKept == choice # "none" => on = (choice = "on")
\* 選んでいなければ、「アプリケーション」フォルダから起動した後はオンになっている。
OnByDefault == [][Launch /\ placed /\ choice = "none" => on']_vars
\* 「アプリケーション」フォルダの外から起動しただけでは、登録しない。
OnlyWhenPlaced == [][Launch /\ ~placed => on' = on]_vars
=============================================================================
