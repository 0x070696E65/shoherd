//! T3 Code のスレッド名、委譲、作業ツリー。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Deserialize;
use shoherd_core::Millis;

use crate::log::parse_time;
use crate::sqlite::{self, Stamp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct T3Thread {
    pub title: Option<String>,
    /// 委譲した側のスレッド
    pub parent: Option<String>,
    /// ほかのスレッドの横に開いた、短いやり取り用のスレッド
    pub is_side_chat: bool,
    pub worktree: Option<PathBuf>,
    /// 利用者がこのスレッドを最後に見た時刻
    pub visited_at: Option<Millis>,
}

/// 終わるまで、スレッドを完了とみなさない裏の処理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct T3Pending {
    pub count: usize,
    /// サインインなど、利用者が何かをするまで終わらない
    pub needs_user: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingTask {
    kind: String,
    #[serde(default)]
    awaited: bool,
    #[serde(default)]
    needs_user_action: bool,
}

/// 完了とみなさない条件は T3 Code と同じ。動かしたままの開発サーバーなどは数えない。
fn pending(tasks: &str) -> Option<T3Pending> {
    let tasks: Vec<PendingTask> = serde_json::from_str(tasks).ok()?;
    let held = tasks
        .iter()
        .filter(|task| task.awaited || !["command", "monitor"].contains(&task.kind.as_str()));
    let count = held.count();
    (count > 0).then(|| T3Pending {
        count,
        needs_user: tasks.iter().any(|task| task.needs_user_action),
    })
}

/// 委譲した作業の1件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct T3Child {
    pub started_at: Option<Millis>,
    pub done: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct T3Data {
    /// ハーネスのセッション ID から、T3 Code のスレッド ID を引く
    pub natives: HashMap<String, String>,
    pub threads: HashMap<String, T3Thread>,
    pub children: HashMap<String, Vec<T3Child>>,
    /// 許可か答えを利用者に求めているスレッドと、最後に求めた時刻
    pub asking: HashMap<String, Millis>,
    /// ハーネスのセッション ID から、応答が終わっても続いている処理を引く
    pub pending: HashMap<String, T3Pending>,
}

impl T3Data {
    /// ハーネスのセッションに対応するスレッドの ID と内容。
    pub fn thread_of(&self, session_id: &str) -> Option<(&str, &T3Thread)> {
        let id = self.natives.get(session_id)?;
        Some((id, self.threads.get(id)?))
    }
}

/// この PC の T3 Code の環境を表す ID。スレッドへのリンクに使う。
pub fn environment_id(home: &Path) -> Option<String> {
    let id = fs::read_to_string(home.join("userdata/environment-id")).ok()?;
    let id = id.trim();
    (!id.is_empty()).then(|| id.to_owned())
}

/// DB が変わったときだけ読み直す。読めない間は、最後に読めた内容を使う。
#[derive(Debug, Default)]
pub struct T3Reader {
    stamp: Option<(PathBuf, Stamp)>,
    data: T3Data,
}

impl T3Reader {
    pub fn refresh(&mut self, home: &Path) -> &T3Data {
        let path = home.join("userdata/statev2.sqlite");
        if !sqlite::is_open(&path) {
            return &self.data;
        }
        let stamp = (path.clone(), sqlite::stamp(&path));
        if self.stamp.as_ref() != Some(&stamp)
            && let Ok(data) = sqlite::read_open(&path, read)
        {
            self.data = data;
            self.stamp = Some(stamp);
        }
        &self.data
    }
}

fn read(db: &Connection) -> rusqlite::Result<T3Data> {
    let mut data = T3Data::default();

    // 同じセッションに複数の記録があれば、新しいほうを使う。
    let mut query = db.prepare(
        "SELECT json_extract(payload_json, '$.nativeThreadRef.nativeId'), thread_id,
                json_extract(payload_json, '$.pendingBackgroundTasks')
         FROM orchestration_v2_projection_provider_threads ORDER BY updated_at",
    )?;
    let rows = query.query_map([], |row| {
        let native: Option<String> = row.get(0)?;
        let thread: Option<String> = row.get(1)?;
        let tasks: Option<String> = row.get(2)?;
        Ok((native, thread, tasks))
    })?;
    for row in rows {
        if let (Some(native), Some(thread), tasks) = row? {
            match tasks.as_deref().and_then(pending) {
                Some(pending) => data.pending.insert(native.clone(), pending),
                None => data.pending.remove(&native),
            };
            data.natives.insert(native, thread);
        }
    }

    let mut query = db.prepare(
        "SELECT thread_id, title, json_extract(payload_json, '$.worktreePath'),
                CASE json_extract(payload_json, '$.lineage.relationshipToParent')
                  WHEN 'subagent' THEN json_extract(payload_json, '$.lineage.parentThreadId') END,
                json_extract(payload_json, '$.lastVisitedAt'),
                json_extract(payload_json, '$.lineage.sideChat')
         FROM orchestration_v2_projection_threads",
    )?;
    let threads = query.query_map([], |row| {
        let worktree: Option<String> = row.get(2)?;
        let visited_at: Option<String> = row.get(4)?;
        let thread = T3Thread {
            title: row.get(1)?,
            parent: row.get(3)?,
            is_side_chat: row.get::<_, Option<bool>>(5)?.unwrap_or_default(),
            worktree: worktree.map(PathBuf::from),
            visited_at: visited_at.as_deref().and_then(parse_time),
        };
        Ok((row.get::<_, String>(0)?, thread))
    })?;
    data.threads = threads.collect::<rusqlite::Result<_>>()?;

    let mut query = db.prepare(
        "SELECT thread_id, status, started_at FROM orchestration_v2_projection_subagents",
    )?;
    let children = query.query_map([], |row| {
        let status: Option<String> = row.get(1)?;
        let started_at: Option<String> = row.get(2)?;
        let child = T3Child {
            started_at: started_at.as_deref().and_then(parse_time),
            done: matches!(
                status.as_deref(),
                Some("completed" | "failed" | "interrupted" | "cancelled" | "idle")
            ),
        };
        Ok((row.get::<_, String>(0)?, child))
    })?;
    for child in children {
        let (thread, child) = child?;
        data.children.entry(thread).or_default().push(child);
    }

    // 後から加わった表なので、なくても、ほかの情報は使う。
    data.asking = read_asking(db).unwrap_or_default();
    Ok(data)
}

fn read_asking(db: &Connection) -> rusqlite::Result<HashMap<String, Millis>> {
    let mut query = db.prepare(
        "SELECT thread_id, max(created_at) FROM orchestration_v2_projection_runtime_requests
         WHERE status = 'pending' GROUP BY thread_id",
    )?;
    let rows = query.query_map([], |row| {
        let created_at: String = row.get(1)?;
        Ok((row.get(0)?, parse_time(&created_at)))
    })?;
    let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let dated = rows.into_iter().filter_map(|(id, at)| Some((id, at?)));
    Ok(dated.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(home: &Path) -> Connection {
        let dir = home.join("userdata");
        fs::create_dir_all(&dir).unwrap();
        let db = Connection::open(dir.join("statev2.sqlite")).unwrap();
        db.execute_batch(
            r#"PRAGMA journal_mode = WAL;
            CREATE TABLE orchestration_v2_projection_provider_threads (thread_id, updated_at, payload_json);
            CREATE TABLE orchestration_v2_projection_threads (thread_id, title, payload_json);
            CREATE TABLE orchestration_v2_projection_subagents (thread_id, status, started_at, payload_json);
            INSERT INTO orchestration_v2_projection_provider_threads VALUES
              ('new', '2', '{"nativeThreadRef":{"nativeId":"n1"}}'),
              ('old', '1', '{"nativeThreadRef":{"nativeId":"n1"}}'),
              ('kid', '1', '{"nativeThreadRef":{"nativeId":"n2"}}'),
              ('x', '1', '{}');
            INSERT INTO orchestration_v2_projection_threads VALUES
              ('new', '親の作業', '{"worktreePath":"/w/a","lineage":{"parentThreadId":null},"lastVisitedAt":"1970-01-01T00:00:01.000Z"}'),
              ('kid', '子の作業', '{"lineage":{"parentThreadId":"new","relationshipToParent":"subagent"}}'),
              ('fork', '分岐', '{"lineage":{"parentThreadId":"new","relationshipToParent":"fork","sideChat":true}}');
            INSERT INTO orchestration_v2_projection_subagents VALUES
              ('new', 'completed', '2026-12-24T00:00:00.000Z', '{}'),
              ('new', 'running', '2026-12-24T00:00:01.000Z', '{}');"#,
        )
        .unwrap();
        db
    }

    #[test]
    fn threads_are_found_by_the_session_id_of_the_harness() {
        let dir = tempfile::tempdir().unwrap();
        let db = database(dir.path());
        let mut reader = T3Reader::default();
        let data = reader.refresh(dir.path());

        let (id, thread) = data.thread_of("n1").unwrap();
        assert_eq!((id, thread.title.as_deref()), ("new", Some("親の作業")));
        assert_eq!(thread.worktree.as_deref(), Some(Path::new("/w/a")));
        assert_eq!(thread.visited_at, Some(1000));
        assert_eq!(data.threads["kid"].visited_at, None);
        assert_eq!(
            data.thread_of("n2").unwrap().1.parent.as_deref(),
            Some("new")
        );
        assert_eq!(data.threads["fork"].parent, None);
        assert!(data.threads["fork"].is_side_chat);
        assert!(!data.threads["new"].is_side_chat);
        let done: Vec<_> = data.children["new"]
            .iter()
            .map(|child| child.done)
            .collect();
        assert_eq!(done, [true, false]);

        // 終了して -wal が消えた後も、最後の内容を使い、新しいファイルを作らない。
        drop(db);
        let files = || fs::read_dir(dir.path().join("userdata")).unwrap().count();
        assert_eq!(files(), 1);
        assert!(reader.refresh(dir.path()).thread_of("n1").is_some());
        assert_eq!(files(), 1);
    }

    #[test]
    fn no_file_of_t3_code_is_changed_by_reading() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        let home = dir.path().join("空白 と?記号%");
        fs::create_dir_all(home.join("userdata")).unwrap();
        let db = database(&original);
        let files = || {
            let entries = fs::read_dir(home.join("userdata")).unwrap();
            let mut files: Vec<_> = entries
                .map(|entry| {
                    let path = entry.unwrap().path();
                    let modified = fs::metadata(&path).unwrap().modified().unwrap();
                    (path.clone(), modified, fs::read(path).unwrap())
                })
                .collect();
            files.sort();
            files
        };
        let mut reader = T3Reader::default();
        for title in ["一", "二"] {
            db.execute(
                "UPDATE orchestration_v2_projection_threads SET title = ? WHERE thread_id = 'new'",
                [title],
            )
            .unwrap();
            // 同じプロセスで開いていると書き込みの可否も共有されるため、写しを読む。
            for entry in fs::read_dir(original.join("userdata")).unwrap() {
                let entry = entry.unwrap();
                fs::copy(entry.path(), home.join("userdata").join(entry.file_name())).unwrap();
            }
            let before = files();
            assert_eq!(before.len(), 3);
            let data = reader.refresh(&home);
            assert_eq!(data.threads["new"].title.as_deref(), Some(title));
            assert!(files() == before);
        }
    }

    #[test]
    fn only_requests_without_an_answer_are_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let db = database(dir.path());
        let mut reader = T3Reader::default();
        assert!(reader.refresh(dir.path()).asking.is_empty());
        db.execute_batch(
            "CREATE TABLE orchestration_v2_projection_runtime_requests (thread_id, status, created_at);
            INSERT INTO orchestration_v2_projection_runtime_requests VALUES
              ('new', 'resolved', '1970-01-01T00:00:09.000Z'),
              ('new', 'pending', '1970-01-01T00:00:01.000Z'),
              ('new', 'pending', '1970-01-01T00:00:02.000Z'),
              ('kid', 'cancelled', '1970-01-01T00:00:03.000Z');",
        )
        .unwrap();
        let asking = &reader.refresh(dir.path()).asking;
        assert_eq!(asking, &HashMap::from([("new".to_owned(), 2000)]));
    }

    #[test]
    fn unknown_schema_keeps_the_last_data() {
        let dir = tempfile::tempdir().unwrap();
        let db = database(dir.path());
        let mut reader = T3Reader::default();
        reader.refresh(dir.path());
        db.execute_batch("DROP TABLE orchestration_v2_projection_subagents")
            .unwrap();
        assert!(reader.refresh(dir.path()).thread_of("n1").is_some());
        assert_eq!(T3Reader::default().refresh(dir.path()), &T3Data::default());
    }

    #[test]
    fn only_work_the_agent_waits_for_holds_the_completion() {
        let held = |tasks: &str| pending(tasks).map(|one| (one.count, one.needs_user));
        assert_eq!(held("[]"), None);
        assert_eq!(held(r#"[{"kind":"command"},{"kind":"monitor"}]"#), None);
        assert_eq!(
            held(r#"[{"kind":"command","awaited":true},{"kind":"subagent"},{"kind":"command"}]"#),
            Some((2, false))
        );
        assert_eq!(
            held(r#"[{"kind":"command","awaited":true,"needsUserAction":true}]"#),
            Some((1, true))
        );
        assert_eq!(held("broken"), None);
    }
}
