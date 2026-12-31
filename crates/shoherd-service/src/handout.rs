//! `shoherd mcp` が、エージェントに渡すために書き出すファイル。規則は specs/Handout.tla
//!
//! 会話の中身なので、起動ごとに分けたフォルダに置き、終わるときに消す。強制的に止められて残ったものは、
//! 次に始まった `shoherd mcp` かアプリが消す。

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::context::{private_folder, safe_name, write_private};
use crate::service::lock;
use crate::settings::hold;

const FOLDER: &str = "mcp";
/// 使っている間だけ鍵をかけておくファイル。
const OWN_LOCK: &str = "lock";
/// ほかの起動が残りを消し終わるのを待つ時間。
const WAIT: Duration = Duration::from_secs(5);

pub struct Handout {
    config: PathBuf,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// 初めて書くまでは作らない
    own: Option<Own>,
    closed: bool,
}

struct Own {
    folder: PathBuf,
    /// 捨てるか、プロセスが終わると外れる
    _lock: File,
}

impl Handout {
    pub fn new(config: &Path) -> Self {
        sweep(config);
        Self {
            config: config.to_owned(),
            state: Mutex::default(),
        }
    }

    /// 本人だけが読めるファイルに書き、その場所を返す。同じ名前なら置き換える。
    pub fn write(&self, names: &[&str], extension: &str, text: &str) -> io::Result<PathBuf> {
        let mut state = lock(&self.state);
        if state.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if !state.own.as_ref().is_some_and(|own| own.folder.is_dir()) {
            state.own = Some(self.make()?);
        }
        let folder = state.own.as_ref().map(|own| own.folder.as_path());
        let folder = folder.ok_or(io::ErrorKind::NotFound)?;
        let names: Vec<_> = names.iter().map(|name| safe_name(name)).collect();
        let path = folder.join(format!("{}.{extension}", names.join("-")));
        // 前に渡したファイルを読んでいるエージェントに、書きかけを見せない。
        let part = folder.join("part");
        write_private(&part, text)?;
        fs::rename(&part, &path)?;
        Ok(path)
    }

    /// 書き出したものを消す。これより後は書かない。
    pub fn close(&self) {
        let mut state = lock(&self.state);
        state.closed = true;
        if let Some(own) = state.own.take() {
            let _ = fs::remove_dir_all(&own.folder);
        }
    }

    fn make(&self) -> io::Result<Own> {
        let _gate = gate(&self.config)?;
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let since = since.unwrap_or_default().as_nanos();
        let folder = root(&self.config).join(format!("{}-{since}", std::process::id()));
        private_folder(&folder)?;
        let file = File::create(folder.join(OWN_LOCK))?;
        // 鍵を使えないファイルシステムでも、渡せるようにする。残りは消えなくなる。
        let _ = file.try_lock();
        Ok(Own {
            folder,
            _lock: file,
        })
    }
}

impl Drop for Handout {
    fn drop(&mut self) {
        self.close();
    }
}

/// 強制的に止められた `shoherd mcp` の残りを消す。
pub(crate) fn sweep(config: &Path) {
    let Ok(folders) = fs::read_dir(root(config)) else {
        return;
    };
    let Ok(_gate) = gate(config) else {
        return;
    };
    for folder in folders.flatten().map(|entry| entry.path()) {
        if !is_held(&folder) {
            let _ = fs::remove_dir_all(&folder);
        }
    }
}

fn root(config: &Path) -> PathBuf {
    config.join(FOLDER)
}

/// 残りを消す間と、フォルダを作って自分の鍵をかけるまで持つ。
fn gate(config: &Path) -> io::Result<File> {
    hold(&config.join("mcp.lock"), WAIT)
}

fn is_held(folder: &Path) -> bool {
    match File::open(folder.join(OWN_LOCK)) {
        // 鍵を使えないときは、使われているとみなす。
        Ok(file) => file.try_lock().is_err(),
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn folders(config: &Path) -> usize {
        fs::read_dir(root(config)).map_or(0, Iterator::count)
    }

    #[test]
    fn a_file_is_replaced_and_readable_only_by_its_owner() {
        let config = tempfile::tempdir().unwrap();
        let handout = Handout::new(config.path());
        assert_eq!(folders(config.path()), 0);

        let path = handout.write(&["a/../b", "1"], "md", "old").unwrap();
        assert_eq!(handout.write(&["a/../b", "1"], "md", "new").unwrap(), path);
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(path.file_name().unwrap(), "a----b-1.md");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        for folder in path.ancestors().skip(1).take(2) {
            assert_eq!(mode(folder), 0o700);
        }

        handout.close();
        assert_eq!(folders(config.path()), 0);
        assert!(handout.write(&["late"], "md", "").is_err());
        assert_eq!(folders(config.path()), 0);
    }

    /// specs/Handout.tla の OwnFolderStays と LeftoversGo。
    #[test]
    fn only_what_nobody_uses_is_swept() {
        let config = tempfile::tempdir().unwrap();
        let used = Handout::new(config.path());
        let path = used.write(&["used"], "md", "").unwrap();
        for name in ["killed", "killed-before-locking"] {
            fs::create_dir_all(root(config.path()).join(name)).unwrap();
        }
        File::create(root(config.path()).join("killed").join(OWN_LOCK)).unwrap();

        let next = Handout::new(config.path());
        assert!(path.is_file());
        assert_eq!(folders(config.path()), 1);
        next.write(&["next"], "md", "").unwrap();
        assert_eq!(folders(config.path()), 2);
        drop(used);
        assert_eq!(folders(config.path()), 1);
    }
}
