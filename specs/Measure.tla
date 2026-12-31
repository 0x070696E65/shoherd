------------------------------ MODULE Measure ------------------------------
(* 時間のかかる計測を裏で続け、呼んだ側を待たせすぎない仕様。               *)
(* 実装は crates/shoherd-cli/src/mcp/storage.rs の Measuring                 *)
(* 呼んだ側は、まだ終わっていないと言われたら、同じ頼み方でもう一度呼ぶ。   *)
EXTENDS Naturals

CONSTANTS
  Length,   \* 計測にかかる時間
  Patience, \* 1回の呼び出しで待つ時間
  Callers,
  Again     \* 測り直しを頼まれたとき。"given" は、まだ渡していない結果があればそれを渡す。
            \* "always" は必ず測り直す

VARIABLES
  left,     \* 計測の残り時間。0 なら動いていない
  running,  \* 動いている計測の数
  result,   \* "none"、"fresh"（まだ渡していない）、"given"
  waited,   \* 呼び出しごとの、待った時間
  calling,  \* "out"、"asking"、"waiting"、"done"
  begun     \* 計測が、自分が最初に頼んだ後に始まったか、または初めて渡されるものか

vars == <<left, running, result, waited, calling, begun>>

Init == /\ left = 0 /\ running = 0 /\ result \in {"none", "given"}
        /\ waited = [c \in Callers |-> 0] /\ calling = [c \in Callers |-> "asking"]
        /\ begun = FALSE

\* どの呼び出しも、測り直しを頼む。いちばん終わりにくい使い方。
Needed == CASE Again = "given" -> result # "fresh"
            [] Again = "always" -> TRUE

Ask(c) == /\ calling[c] = "asking"
          /\ calling' = [calling EXCEPT ![c] = "waiting"]
          /\ waited' = [waited EXCEPT ![c] = 0]
          /\ IF running = 0 /\ Needed
             THEN left' = Length /\ running' = running + 1 /\ result' = "none" /\ begun' = TRUE
             ELSE UNCHANGED <<left, running, result, begun>>

Tick == /\ running > 0 /\ left > 0 /\ left' = left - 1
        /\ \A c \in Callers: calling[c] = "waiting" => waited[c] < Patience
        /\ waited' = [c \in Callers |-> IF calling[c] = "waiting" THEN waited[c] + 1 ELSE waited[c]]
        /\ UNCHANGED <<running, result, calling, begun>>

Finish == /\ running > 0 /\ left = 0 /\ running' = running - 1 /\ result' = "fresh"
          /\ UNCHANGED <<left, waited, calling, begun>>

Get(c) == /\ calling[c] = "waiting" /\ running = 0 /\ result # "none"
          /\ calling' = [calling EXCEPT ![c] = "done"] /\ result' = "given"
          /\ UNCHANGED <<left, running, waited, begun>>

GiveUp(c) == /\ calling[c] = "waiting" /\ running > 0 /\ waited[c] >= Patience
             /\ calling' = [calling EXCEPT ![c] = "asking"]
             /\ UNCHANGED <<left, running, result, waited, begun>>

Next == Tick \/ Finish \/ \E c \in Callers: Ask(c) \/ Get(c) \/ GiveUp(c)
\* 答えの用意ができても、別の呼び出しが先に渡すことがある。
Spec == Init /\ [][Next]_vars /\ WF_vars(Tick) /\ WF_vars(Finish)
             /\ \A c \in Callers: SF_vars(Ask(c)) /\ WF_vars(Get(c)) /\ WF_vars(GiveUp(c))

\* 同時に2つは測らない。
OneAtATime == running <= 1
\* 頼む前からあった古い結果を、測り直したものとして渡さない。
NotStale == (\E c \in Callers: calling[c] = "done") => begun
\* 1回で待ちきれなくても、呼び続ければ必ず答えが返る。
EveryoneIsAnswered == \A c \in Callers: <>(calling[c] = "done")
=============================================================================
