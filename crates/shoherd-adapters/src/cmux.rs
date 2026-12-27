//! cmux が、ターミナルで動くエージェントについて残している記録。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;
use serde_json::Value;
use shoherd_core::Millis;

/// セッションが動いている、または最後に動いていた cmux の画面。
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CmuxSurface {
    pub workspace_id: String,
    pub surface_id: String,
    pub pid: Option<u32>,
    #[serde(rename = "pidStartSeconds")]
    started_seconds: Option<i64>,
}

impl CmuxSurface {
    pub fn started_at(&self) -> Option<Millis> {
        self.started_seconds.map(|seconds| seconds * 1000)
    }
}

#[derive(Deserialize)]
struct Records {
    sessions: HashMap<String, Value>,
}

type Stamps = [Option<SystemTime>; 2];

/// ファイルが変わったときだけ読み直す。読めない間は、最後に読めた内容を使う。
#[derive(Debug, Default)]
pub struct CmuxReader {
    stamps: Option<(PathBuf, Stamps)>,
    surfaces: HashMap<String, CmuxSurface>,
}

impl CmuxReader {
    /// ハーネスのセッション ID から画面を引く表。
    pub fn refresh(&mut self, home: &Path) -> &HashMap<String, CmuxSurface> {
        let files = ["claude", "codex"].map(|tool| home.join(format!("{tool}-hook-sessions.json")));
        let modified = |path: &PathBuf| fs::metadata(path).and_then(|file| file.modified()).ok();
        let stamps = (home.to_owned(), files.each_ref().map(modified));
        if self.stamps.as_ref() == Some(&stamps) {
            return &self.surfaces;
        }
        let existing = files.iter().filter(|path| path.exists());
        if let Some(found) = existing.map(|path| read(path)).collect::<Option<Vec<_>>>() {
            self.surfaces = found.into_iter().flatten().collect();
            self.stamps = Some(stamps);
        }
        &self.surfaces
    }
}

/// 形の違う項目は飛ばす。ファイル全体を読めなければ `None`
fn read(path: &Path) -> Option<Vec<(String, CmuxSurface)>> {
    let records: Records = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let surface = |(id, value)| Some((id, serde_json::from_value(value).ok()?));
    Some(records.sessions.into_iter().filter_map(surface).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_are_found_by_the_session_of_the_harness() {
        let home = tempfile::tempdir().unwrap();
        let mut reader = CmuxReader::default();
        assert!(reader.refresh(home.path()).is_empty());

        let claude = home.path().join("claude-hook-sessions.json");
        let codex = home.path().join("codex-hook-sessions.json");
        fs::write(
            &claude,
            r#"{"version":1,"sessions":{
                "s1":{"workspaceId":"w1","surfaceId":"f1","pid":7,"pidStartSeconds":5,"cwd":"/w"},
                "s2":{"workspaceId":"w1"}}}"#,
        )
        .unwrap();
        fs::write(
            &codex,
            r#"{"sessions":{"s3":{"workspaceId":"w2","surfaceId":"f3"}}}"#,
        )
        .unwrap();
        let surfaces = reader.refresh(home.path());
        assert_eq!(surfaces.len(), 2);
        assert_eq!(surfaces["s1"].started_at(), Some(5000));
        assert_eq!(surfaces["s3"].surface_id, "f3");
        assert_eq!(surfaces["s3"].pid, None);

        // 書いている途中のファイルを読んでも、分かっていたことは忘れない。
        fs::write(&claude, "{").unwrap();
        assert_eq!(reader.refresh(home.path()).len(), 2);
    }
}
