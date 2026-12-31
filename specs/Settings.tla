------------------------------ MODULE Settings ------------------------------
(* 設定ファイルを、アプリと `shoherd` コマンドが同時に書く仕様。           *)
(* 実装は crates/shoherd-service/src/settings.rs の Store                    *)
(* 中身は、加えた変更の集まりとして表す。ファイルは名前の付け替えで置き換え、 *)
(* 書きかけは見えない。                                                      *)
EXTENDS Naturals, FiniteSets

CONSTANTS
  App,       \* 開いたままで、設定を覚えているもの
  Command,   \* 1回ごとに終わるもの
  MaxChange, \* それぞれが加える変更の数
  Base,      \* 変更を加える元。"file" は鍵をかけて読み直したもの、"memory" は覚えているもの
  Lock,      \* 鍵。"system" は OS の鍵で、止まれば外れる。"file" は鍵のファイルを作って消す。
             \* "none" はかけない
  Stamp      \* 更新の印を取る時。"with" は中身と同じもの、"after" は読み終わった後

Writers == {App, Command}
Nobody == "nobody"

VARIABLES
  file,      \* ファイルの中身
  version,   \* 何回目に置き換えたものか。更新時刻に当たる
  holder,    \* 鍵を持つもの
  step,      \* それぞれが、保存のどこまで進んだか
  base,      \* それぞれが、変更を加える元
  known,     \* それぞれが覚えている中身
  stamp,     \* 覚えている中身の印
  made,      \* それぞれが加えた変更の数
  kept,      \* 保存できたと利用者に伝えた変更
  crashed    \* 途中で止まったことがあるか。1回だけ調べる

vars == <<file, version, holder, step, base, known, stamp, made, kept, crashed>>

Init == /\ file = {} /\ version = 0 /\ holder = Nobody
        /\ step = [w \in Writers |-> "idle"] /\ base = [w \in Writers |-> {}]
        /\ known = [w \in Writers |-> {}] /\ stamp = [w \in Writers |-> 0]
        /\ made = [w \in Writers |-> 0] /\ kept = {} /\ crashed = FALSE

Go(w, next) == step' = [step EXCEPT ![w] = next]

Take(w) == /\ step[w] = "idle" /\ made[w] < MaxChange
           /\ Lock # "none" => holder = Nobody
           /\ holder' = IF Lock = "none" THEN holder ELSE w
           /\ made' = [made EXCEPT ![w] = @ + 1] /\ Go(w, "taken")
           /\ UNCHANGED <<file, version, base, known, stamp, kept, crashed>>

Read(w) == /\ step[w] = "taken" /\ Go(w, "read")
           /\ base' = [base EXCEPT ![w] = IF Base = "file" THEN file ELSE known[w]]
           /\ UNCHANGED <<file, version, holder, known, stamp, made, kept, crashed>>

Write(w) == /\ step[w] = "read" /\ Go(w, "written")
            /\ file' = base[w] \cup {<<w, made[w]>>} /\ version' = version + 1
            /\ known' = [known EXCEPT ![w] = file'] /\ stamp' = [stamp EXCEPT ![w] = version']
            /\ UNCHANGED <<holder, base, made, kept, crashed>>

Release(w) == /\ step[w] = "written" /\ Go(w, "idle")
              /\ holder' = IF holder = w THEN Nobody ELSE holder
              /\ kept' = kept \cup {<<w, made[w]>>}
              /\ UNCHANGED <<file, version, base, known, stamp, made, crashed>>

\* アプリは監視のたびに、更新の印が違えば読み直す。
Look == /\ step[App] = "idle" /\ stamp[App] # version
        /\ known' = [known EXCEPT ![App] = file]
        /\ IF Stamp = "with"
           THEN stamp' = [stamp EXCEPT ![App] = version] /\ UNCHANGED step
           ELSE Go(App, "looked") /\ UNCHANGED stamp
        /\ UNCHANGED <<file, version, holder, base, made, kept, crashed>>
Note == /\ step[App] = "looked" /\ Go(App, "idle") /\ stamp' = [stamp EXCEPT ![App] = version]
        /\ UNCHANGED <<file, version, holder, base, known, made, kept, crashed>>

\* 強制的に止められ、もう一度始まった。始めにファイルを読む。
Crash(w) == /\ ~crashed /\ crashed' = TRUE /\ step[w] # "idle" /\ Go(w, "idle")
            /\ holder' = IF holder = w /\ Lock = "system" THEN Nobody ELSE holder
            /\ known' = [known EXCEPT ![w] = file] /\ stamp' = [stamp EXCEPT ![w] = version]
            /\ UNCHANGED <<file, version, base, made, kept>>

Save(w) == Take(w) \/ Read(w) \/ Write(w) \/ Release(w)
Next == Look \/ Note \/ \E w \in Writers: Save(w) \/ Crash(w)
Spec == Init /\ [][Next]_vars /\ WF_vars(Look) /\ WF_vars(Note)
             /\ \A w \in Writers: SF_vars(Save(w))

\* どちらが書いた変更も失われない。
NothingIsLost == kept \subseteq file
\* 止まっても、鍵が残らない。
LockIsHeldByAWriter == holder # Nobody => step[holder] \in {"taken", "read", "written"}
\* アプリの覚えている中身は、いつかファイルと同じになる。
AppCatchesUp == <>[](known[App] = file)
\* 加えた変更は、途中で止まらないかぎり、すべて保存できる。
EveryChangeIsSaved == <>[](\A w \in Writers: made[w] = MaxChange /\ step[w] = "idle")
=============================================================================
