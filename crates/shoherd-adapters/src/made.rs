//! 1つの会話で、エージェントが作ったファイルとフォルダを探す。
//!
//! ファイルを書くツールは、書いた場所がログに残る。コマンドが作ったものは残らないので、動いていた間に、
//! その場所にできたものを、作ったものとみなす。

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use shoherd_core::{Action, Harness, Millis};

use crate::calls::CallReader;
use crate::commands::{Places, Scanned, Timeline, is_protected, scan};
use crate::discover::to_millis;
use crate::disk::{Size, usage_of};
use crate::folders::{GitFolders, is_rebuilt};
use crate::tally::crew;

/// ファイルを書くツールが扱った、1つのファイル。
#[derive(Debug, Clone)]
struct Written {
    path: PathBuf,
    start: Millis,
    /// まだ終わっていなければ `None`
    end: Option<Millis>,
}

/// ファイルを書くツールが扱ったもの。名前は、呼び出しごとの ID。
#[derive(Debug, Clone, Default)]
pub(crate) struct Writes {
    waiting: HashMap<String, Written>,
    done: Vec<Written>,
}

impl Writes {
    pub fn open(&mut self, id: &str, start: Millis, path: impl AsRef<Path>) {
        let written = Written {
            path: path.as_ref().to_owned(),
            start,
            end: None,
        };
        self.waiting.insert(id.to_owned(), written);
    }

    pub fn close(&mut self, id: &str, at: Millis) {
        if let Some(mut written) = self.waiting.remove(id) {
            written.end = Some(at);
            self.done.push(written);
        }
    }

    pub fn cancel(&mut self, id: &str) {
        self.waiting.remove(id);
    }

    pub fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub fn extend(&mut self, others: Option<&Self>) {
        self.done
            .extend(others.into_iter().flat_map(Self::all).cloned());
    }

    fn all(&self) -> impl Iterator<Item = &Written> {
        self.done.iter().chain(self.waiting.values())
    }
}

/// エージェントが作り、今も残っているもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// リンクを解決した場所
    pub path: PathBuf,
    pub is_folder: bool,
    pub size: Size,
}

/// 1つの会話のログ。サブエージェントのものも含む。2回目からは、増えた分だけを読む。
pub struct MadeReader {
    harness: Harness,
    calls: CallReader,
    /// Claude Code と Codex は、大きなログから要る行だけを読む
    scanned: HashMap<PathBuf, (Harness, Scanned)>,
}

impl MadeReader {
    pub fn new(harness: Harness, log: PathBuf) -> Self {
        Self {
            harness,
            calls: CallReader::with_writes(harness, log),
            scanned: HashMap::new(),
        }
    }

    pub fn log(&self) -> &Path {
        self.calls.log()
    }

    /// 読むファイル。
    pub fn files(&self) -> Vec<PathBuf> {
        self.calls.files()
    }

    /// 作ったもの。中のフォルダも作っていれば、一番外側だけにする。
    pub fn read(&mut self, cwd: Option<&Path>, home: &Path, now: Millis) -> io::Result<Vec<Made>> {
        let mut places = Places::strict(home);
        let cwd = cwd.unwrap_or(Path::new("/"));
        let (logs, writes) = match self.harness {
            Harness::ClaudeCode | Harness::Codex => self.scan(&mut places, now)?,
            Harness::Agy | Harness::Grok | Harness::OpenCode => {
                self.follow(cwd, &mut places, now)?
            }
        };
        let mut writes: Vec<_> = writes.all().cloned().collect();
        for written in &mut writes {
            written.path = cwd.join(&written.path);
        }
        writes.retain(|written| !is_protected(&written.path, home));

        let started = logs.iter().filter_map(|(_, scanned)| scanned.started_at());
        let started_at = started.chain(writes.iter().map(|one| one.start)).min();
        let mut places: Vec<_> = logs.iter().flat_map(|(_, one)| one.places()).collect();
        // 外側から順に並ぶので、すでに選んだものの中を除ける。
        places.sort_unstable();
        let mut roots = places.clone();
        roots.dedup_by(|root, last| root.starts_with(last));
        let search = Search {
            timeline: Timeline::of(logs.iter().collect()),
            places,
            git: GitFolders::before(started_at.unwrap_or(now)),
            now,
        };
        Ok(crew().install(|| {
            let walked = roots.par_iter().flat_map_iter(|root| search.look(root));
            let written = writes.par_iter().filter_map(|one| search.written(one));
            let mut found: Vec<PathBuf> = walked.chain(written).collect();
            found.sort_unstable();
            found.dedup_by(|path, last| path.starts_with(last));
            found.into_par_iter().filter_map(measured).collect()
        }))
    }

    fn scan(
        &mut self,
        places: &mut Places,
        now: Millis,
    ) -> io::Result<(Vec<(Harness, Scanned)>, Writes)> {
        for path in self.calls.files() {
            let (harness, scanned) = self.scanned.entry(path.clone()).or_insert_with(|| {
                let mut scanned = Scanned::default();
                scanned.writes = Some(Writes::default());
                (self.harness, scanned)
            });
            match scan(*harness, &path, scanned, places) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        let mut writes = Writes::default();
        let mut logs = Vec::new();
        for (harness, scanned) in self.scanned.values() {
            writes.extend(scanned.writes.as_ref());
            logs.push((*harness, scanned.until(now, places)));
        }
        Ok((logs, writes))
    }

    fn follow(
        &mut self,
        cwd: &Path,
        places: &mut Places,
        now: Millis,
    ) -> io::Result<(Vec<(Harness, Scanned)>, Writes)> {
        let mut scanned = Scanned::default();
        for call in self.calls.read(0)? {
            if let Action::Command { command } = &call.action {
                let end = call.ended_at.unwrap_or(now);
                scanned.add(call.started_at, end, places.of(cwd, command));
            }
        }
        Ok((vec![(self.harness, scanned)], self.calls.writes()?))
    }
}

struct Search<'a> {
    timeline: Timeline<'a>,
    /// コマンドを動かした場所と、コマンドに書かれた場所。名前の順
    places: Vec<&'a Path>,
    /// 会話が始まる前から、Git で管理していたもの
    git: GitFolders,
    now: Millis,
}

impl Search<'_> {
    /// `path` か、その中で作ったもの。
    fn look(&self, path: &Path) -> Vec<PathBuf> {
        let Ok(metadata) = fs::symlink_metadata(path) else {
            return Vec::new();
        };
        if self.is_made(path, &metadata) {
            return vec![path.to_owned()];
        }
        if !metadata.is_dir() {
            return Vec::new();
        }
        // 前からあれば、動かしたプログラムが中身を入れ替えているだけのことが多い。
        if is_rebuilt(path) || self.git.skips(path) {
            return self.named(path);
        }
        let entries = fs::read_dir(path).into_iter().flatten().flatten();
        let inside: Vec<_> = entries
            .filter(|entry| entry.file_name() != ".git" && entry.file_name() != ".DS_Store")
            .map(|entry| entry.path())
            .collect();
        let found = inside.par_iter().flat_map_iter(|path| self.look(path));
        found.collect()
    }

    /// `folder` の中で、コマンドに書かれたもの。
    fn named(&self, folder: &Path) -> Vec<PathBuf> {
        let from = self.places.partition_point(|place| *place < folder);
        let inside = self.places[from..].iter();
        let inside = inside.take_while(|place| place.starts_with(folder));
        let made = inside.filter(|place| {
            let metadata = fs::symlink_metadata(place);
            metadata.is_ok_and(|metadata| self.is_made(place, &metadata))
        });
        made.map(|place| place.to_path_buf()).collect()
    }

    fn is_made(&self, path: &Path, metadata: &Metadata) -> bool {
        let born = born_at(metadata);
        born.is_some_and(|born| self.timeline.maker(path, born).is_some()) && !self.is_old(path)
    }

    /// ツールが書いたファイルか、そのときに一緒にできたフォルダ。
    fn written(&self, written: &Written) -> Option<PathBuf> {
        let holder = written.path.parent()?;
        // ファイルが後で消えていても、フォルダは残っていることがある。
        let holder = holder.canonicalize().ok()?;
        let path = holder.join(written.path.file_name()?);
        let since = written.start - Timeline::SLACK;
        let until = written.end.unwrap_or(self.now) + Timeline::SLACK;
        let born = |path: &Path| born_at(&fs::symlink_metadata(path).ok()?);
        // 書いた後の編集で、作り直されることもある。
        let is_made = born(&path).is_some_and(|born| born >= since) && !self.is_old(&path);
        let folders = holder.ancestors();
        let made = folders.take_while(|dir| {
            born(dir).is_some_and(|born| (since..=until).contains(&born)) && !self.is_old(dir)
        });
        made.last()
            .map(Path::to_owned)
            .or_else(|| is_made.then_some(path))
    }

    fn is_old(&self, path: &Path) -> bool {
        self.git.tracks(path) == Some(true)
    }
}

/// 作られた時刻。取れない環境では、エージェントが作ったか分からない。
fn born_at(metadata: &Metadata) -> Option<Millis> {
    to_millis(metadata.created()).ok()
}

fn measured(path: PathBuf) -> Option<Made> {
    let metadata = fs::symlink_metadata(&path).ok()?;
    let is_folder = metadata.is_dir();
    let mut size = Size::default();
    if is_folder {
        size = usage_of(&path);
    } else {
        size.add(&metadata);
    }
    Some(Made {
        path,
        is_folder,
        size,
    })
}

#[cfg(all(test, unix))]
mod tests {
    use std::process::Command;
    use std::thread::sleep;
    use std::time::{Duration, SystemTime};

    use serde_json::{Value, json};

    use super::*;

    const MINUTE: Millis = 60_000;

    struct Scene {
        home: PathBuf,
        app: PathBuf,
        now: Millis,
        _dir: tempfile::TempDir,
    }

    fn time(at: Millis) -> String {
        jiff::Timestamp::from_millisecond(at).unwrap().to_string()
    }

    impl Scene {
        /// 1時間前から Git で管理しているファイルと、無視するフォルダがあるリポジトリ。
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().canonicalize().unwrap();
            let app = home.join("work/app");
            let mut scene = Self {
                now: to_millis(Ok(SystemTime::now())).unwrap(),
                home,
                app,
                _dir: dir,
            };
            scene.put("src/old.ts");
            scene.put("logs/old");
            fs::write(scene.app.join(".gitignore"), "logs\n").unwrap();
            let past = time(scene.now - 60 * MINUTE);
            let commit = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
            let commit = [&commit[..], &["commit", "-qm", "a"]].concat();
            for args in [&["init", "-q"][..], &["add", "."], &commit] {
                let mut git = Command::new("git");
                git.arg("-C").arg(&scene.app).args(args);
                git.env("GIT_COMMITTER_DATE", &past);
                assert!(git.status().unwrap().success());
            }
            // ここまでにできたものが、この後の操作と同じ時刻とみなされないようにする。
            sleep(Duration::from_millis(Timeline::SLACK.unsigned_abs() + 200));
            scene.now = to_millis(Ok(SystemTime::now())).unwrap();
            scene
        }

        fn put(&self, name: &str) {
            let path = self.app.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "data").unwrap();
        }

        fn read(&self, harness: Harness, name: &str, lines: &[Value]) -> Vec<String> {
            let log = self.home.join(name);
            fs::create_dir_all(log.parent().unwrap()).unwrap();
            let lines: Vec<_> = lines.iter().map(Value::to_string).collect();
            fs::write(&log, lines.join("\n") + "\n").unwrap();
            let mut reader = MadeReader::new(harness, log);
            let made = reader.read(Some(&self.app), &self.home, self.now + MINUTE);
            let names = made.unwrap().into_iter().map(|one| {
                let name = one.path.strip_prefix(&self.home).unwrap();
                name.display().to_string() + if one.is_folder { "/" } else { "" }
            });
            names.collect()
        }

        fn claude(&self, lines: &[Value]) -> Vec<String> {
            self.read(Harness::ClaudeCode, ".claude/projects/app/s.jsonl", lines)
        }

        fn use_tool(&self, id: &str, at: Millis, tool: &str, input: &Value) -> Value {
            json!({"type": "assistant", "timestamp": time(self.now + at), "cwd": self.app,
                   "message": {"content": [{"type": "tool_use", "id": id, "name": tool, "input": input}]}})
        }

        fn end(&self, id: &str, at: Millis, result: &Value) -> Value {
            json!({"type": "user", "timestamp": time(self.now + at), "toolUseResult": result,
                   "message": {"content": [{"type": "tool_result", "tool_use_id": id}]}})
        }
    }

    #[test]
    fn what_a_command_made_is_found() {
        let scene = Scene::new();
        scene.put("src/new.ts");
        scene.put("out/a/b.txt");
        scene.put("logs/runtime");
        scene.put("logs/report");
        let run = json!({"command": "make > logs/report"});
        let running = scene.use_tool("a", 0, "Bash", &run);
        let made = [
            // 前から Git にあるものは、作り直されていても出さない。
            // 無視するフォルダの中は、コマンドに書かれたものだけを出す。
            "work/app/logs/report",
            "work/app/out/",
            "work/app/src/new.ts",
        ];
        // まだ終わっていないコマンドが作ったものも出す。
        assert_eq!(scene.claude(std::slice::from_ref(&running)), made);
        let ended = scene.end("a", MINUTE, &json!({}));
        assert_eq!(scene.claude(&[running.clone(), ended]), made);

        // ほかの時間に動いていたコマンドは、関係がない。
        let earlier = scene.use_tool("a", -2 * MINUTE, "Bash", &run);
        let ended = scene.end("a", -MINUTE, &json!({}));
        assert_eq!(scene.claude(&[earlier, ended]), Vec::<String>::new());
    }

    #[test]
    fn files_written_by_a_tool_are_found() {
        let scene = Scene::new();
        scene.put("docs/plan.md");
        scene.put("src/old.ts");
        let write = |id: &str, name: &str| {
            let input = json!({"file_path": scene.app.join(name), "content": ""});
            scene.use_tool(id, 0, "Write", &input)
        };
        let done = |id: &str, kind: &str| scene.end(id, MINUTE, &json!({"type": kind}));
        let lines = [
            write("a", "docs/plan.md"),
            done("a", "create"),
            write("b", "src/old.ts"),
            done("b", "update"),
            write("c", "src/failed.ts"),
        ];
        // 書いたときに一緒にできたフォルダは、フォルダとして出す。
        assert_eq!(scene.claude(&lines), ["work/app/docs/"]);

        let change = |name: &str, kind: &str| {
            json!({"timestamp": time(scene.now + 5000), "type": "event_msg", "payload": {"type": "item_completed",
                   "item": {"type": "FileChange", "changes": {scene.app.join(name).to_str().unwrap(): {"type": kind}}}}})
        };
        let lines = [
            change("docs/plan.md", "add"),
            change("src/old.ts", "update"),
        ];
        let codex = scene.read(Harness::Codex, ".codex/sessions/r.jsonl", &lines);
        assert_eq!(codex, ["work/app/docs/"]);
    }

    #[test]
    fn grok_and_agy_logs_tell_what_was_written() {
        let scene = Scene::new();
        scene.put("a.md");
        scene.put("b.md");
        scene.put("src/old.ts");
        let tool = |name: &str, input: Value| {
            json!({"timestamp": scene.now / 1000 + 1, "params": {"update": {"sessionUpdate": "tool_call",
                   "toolCallId": input["file_path"], "title": name, "rawInput": input}}})
        };
        let path = |name: &str| scene.app.join(name);
        fs::create_dir_all(scene.home.join("grok")).unwrap();
        let lines = [
            tool("write", json!({"file_path": path("a.md")})),
            tool(
                "search_replace",
                json!({"file_path": path("b.md"), "old_string": "x"}),
            ),
            tool("write", json!({"file_path": path("src/old.ts")})),
        ];
        let lines = lines.map(|line| line.to_string()).join("\n") + "\n";
        fs::write(scene.home.join("grok/updates.jsonl"), lines).unwrap();
        let grok = scene.read(Harness::Grok, "grok/events.jsonl", &[]);
        assert_eq!(grok, ["work/app/a.md"]);

        let step = json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": time(scene.now),
                          "tool_calls": [{"name": "write_to_file", "args": {"TargetFile": json!(path("b.md")).to_string()}}]});
        let agy = scene.read(Harness::Agy, "agy/transcript.jsonl", &[step]);
        assert_eq!(agy, ["work/app/b.md"]);
    }

    #[test]
    fn folders_outside_the_work_are_not_searched() {
        let scene = Scene::new();
        fs::create_dir_all(scene.home.join("work/other/made")).unwrap();
        let run = |command: &str| {
            let input = json!({"command": command});
            scene.claude(&[scene.use_tool("a", 0, "Bash", &input)])
        };
        // 作業フォルダの外側は、ほかのプログラムも使う。
        assert_eq!(run("cd src && ls .."), Vec::<String>::new());
        assert_eq!(run("ls ../.."), Vec::<String>::new());
        assert_eq!(run("mkdir -p ../other/made"), ["work/other/made/"]);
    }
}
