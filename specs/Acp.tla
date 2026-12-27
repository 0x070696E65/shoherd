-------------------------------- MODULE Acp --------------------------------
(* Antigravity に、ACP で効果音やアイコンの設計を頼むやり取りの仕様。       *)
(* 実装は crates/shoherd-service/src/acp.rs                                  *)
(* 相手は、いつ許可を求めても、黙り込んでも、途中で終わってもよい。どう     *)
(* 振る舞っても、ツールを動かさせず、待ち続けず、使っているフォルダを       *)
(* 消さないことを確かめる。                                                  *)
(*                                                                            *)
(* 仮定                                                                       *)
(* - 相手は、許可を断られたツールを動かさない。                              *)
(* - 終わらせたプロセスは、必ず終わる。                                      *)
EXTENDS Naturals

CONSTANTS
  Limit,      \* 待つ時間の上限
  Permit,     \* "reject" は今の規則。"allow" は、許可を求められたら認める規則
  Waits,      \* "limited" は今の規則。"forever" は、返事が来るまで待つ規則
  Removes     \* "after" は今の規則。"before" は、終わるのを待たずにフォルダを消す規則

VARIABLES
  step,       \* 頼む側の段階。"open"、"choose"、"ask"、"close"、"done"
  waiting,    \* 返事を待っているか
  model,      \* 相手が使うモデル。"usual" か "chosen"
  asking,     \* 相手が許可を求めて待っているか
  ran,        \* 相手がツールを動かしたか
  whole,      \* 相手が最後まで答えたか
  alive,      \* 相手のプロセスが動いているか
  folder,     \* 相手が使うフォルダがあるか
  clock,
  result      \* "none"、"answer"、"failed"、"timeout"

peer == <<model, asking, ran, whole, alive>>
vars == <<step, waiting, peer, folder, clock, result>>

Init ==
  /\ step = "open" /\ waiting = FALSE /\ model = "usual" /\ asking = FALSE
  /\ ran = FALSE /\ whole = FALSE /\ alive = TRUE /\ folder = TRUE
  /\ clock = 0 /\ result = "none"

IsTalking == step \in {"open", "choose", "ask"}
Following == [open |-> "choose", choose |-> "ask", ask |-> "close"]
Finish(why) == step' = "close" /\ waiting' = FALSE /\ result' = why

-----------------------------------------------------------------------------
\* 頼む側
Send == /\ IsTalking /\ ~waiting /\ alive /\ waiting' = TRUE
        /\ UNCHANGED <<step, peer, folder, clock, result>>
Permission ==
  /\ IsTalking /\ asking /\ alive
  /\ asking' = FALSE /\ ran' = (ran \/ Permit = "allow")
  /\ UNCHANGED <<step, waiting, model, whole, alive, folder, clock, result>>
\* 相手が先に終わった。
Lost == IsTalking /\ ~alive /\ Finish("failed") /\ UNCHANGED <<peer, folder, clock>>
GiveUp == /\ IsTalking /\ Waits = "limited" /\ clock = Limit /\ Finish("timeout")
          /\ UNCHANGED <<peer, folder, clock>>
\* 入力を閉じ、終わらなければ終わらせる。
Stop == /\ step = "close" /\ alive /\ alive' = FALSE
        /\ UNCHANGED <<step, waiting, model, asking, ran, whole, folder, clock, result>>
Remove == /\ step = "close" /\ folder /\ (Removes = "before" \/ ~alive) /\ folder' = FALSE
          /\ UNCHANGED <<step, waiting, peer, clock, result>>
Leave == /\ step = "close" /\ ~alive /\ ~folder /\ step' = "done"
         /\ UNCHANGED <<waiting, peer, folder, clock, result>>

-----------------------------------------------------------------------------
\* 相手
Reply ==
  /\ IsTalking /\ waiting /\ alive /\ ~asking
  /\ model' = IF step = "choose" THEN "chosen" ELSE model
  /\ whole' = (step = "ask")
  /\ step' = Following[step] /\ waiting' = FALSE
  /\ result' = IF step = "ask" THEN "answer" ELSE result
  /\ UNCHANGED <<asking, ran, alive, folder, clock>>
Refuse == /\ IsTalking /\ waiting /\ alive /\ Finish("failed")
          /\ UNCHANGED <<peer, folder, clock>>
AskPermission == /\ step = "ask" /\ waiting /\ alive /\ ~asking /\ asking' = TRUE
                 /\ UNCHANGED <<step, waiting, model, ran, whole, alive, folder, clock, result>>
Die == /\ alive /\ alive' = FALSE
       /\ UNCHANGED <<step, waiting, model, asking, ran, whole, folder, clock, result>>
Tick == /\ clock < Limit /\ IsTalking /\ clock' = clock + 1
        /\ UNCHANGED <<step, waiting, peer, folder, result>>

Own == Send \/ Permission \/ Lost \/ GiveUp \/ Stop \/ Remove \/ Leave
Next == Own \/ Reply \/ Refuse \/ AskPermission \/ Die \/ Tick
Spec == Init /\ [][Next]_vars /\ WF_vars(Send) /\ WF_vars(Lost) /\ WF_vars(GiveUp)
             /\ WF_vars(Stop) /\ WF_vars(Remove) /\ WF_vars(Leave) /\ WF_vars(Tick)

-----------------------------------------------------------------------------
NothingRuns == ~ran
\* 動いている相手から、フォルダを取り上げない。
FolderOutlives == alive => folder
\* 選んだモデルに切り替わる前に頼まない。
AsksTheChosen == (step = "ask" \/ result = "answer") => model = "chosen"
AnswerIsWhole == result = "answer" => whole
\* どう振る舞われても、いつかは終わり、フォルダも残らない。
AlwaysEnds == <>(step = "done")
=============================================================================
