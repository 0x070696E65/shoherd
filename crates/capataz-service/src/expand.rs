//! 圧縮された会話を、エディタで読めるように展開したコピーを作る。
//!
//! 会話の中身なので、自分だけが読める一時フォルダに置く。書き換えても元の会話には反映されないので、
//! 読み取り専用にする。

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use capataz_adapters::open_log;

use crate::agent::temporary_name;
use crate::service::lock;

/// コピーを残しておく時間。エディタで読み終えたかは分からない。
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// 展開した大きさの上限。これより大きいと、エディタでも読めない。
const LIMIT: u64 = 1 << 30;
const SUFFIX: &str = "-expanded";

pub fn is_compressed(path: &Path) -> bool {
    path.extension().is_some_and(|kind| kind == "zst")
}

/// 展開したコピーの場所を返す。起動している間は、同じ会話に同じコピーを使う。
pub fn expand(path: &Path) -> io::Result<PathBuf> {
    static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
    // 続けて押されても、書いている途中のコピーを開かない。
    let mut folder = lock(&FOLDER);
    let temporary = std::env::temp_dir();
    remove_old(&temporary, SystemTime::now());
    let folder = match folder.take().filter(|known| is_private(known)) {
        Some(known) => folder.insert(known),
        None => {
            let new = temporary.join(temporary_name() + SUFFIX);
            DirBuilder::new().mode(0o700).create(&new)?;
            folder.insert(new)
        }
    };
    expand_into(path, folder, LIMIT)
}

/// 自分だけが使えるフォルダか。消された後に、共有の一時フォルダで、ほかの利用者が同じ名前のものを
/// 作れる。
fn is_private(folder: &Path) -> bool {
    let own = rustix::process::geteuid().as_raw();
    fs::symlink_metadata(folder)
        .is_ok_and(|it| it.is_dir() && it.uid() == own && it.mode().trailing_zeros() >= 6)
}

fn expand_into(path: &Path, folder: &Path, limit: u64) -> io::Result<PathBuf> {
    let copy = folder.join(path.file_stem().ok_or(io::ErrorKind::InvalidInput)?);
    let modified = |path: &Path| fs::metadata(path)?.modified();
    let source = modified(path)?;
    if modified(&copy).is_ok_and(|made| made >= source) {
        return Ok(copy);
    }
    let mut log = open_log(path)?.take(limit + 1);
    let _ = fs::remove_file(&copy);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(&copy)?;
    let written = io::copy(&mut log, &mut file).and_then(|len| {
        let is_within = len <= limit;
        is_within
            .then_some(())
            .ok_or_else(|| io::ErrorKind::FileTooLarge.into())
    });
    if let Err(error) = written {
        let _ = fs::remove_file(&copy);
        return Err(error);
    }
    Ok(copy)
}

/// 前に作ったコピーのうち、古いものを消す。
fn remove_old(temporary: &Path, now: SystemTime) {
    let is_ours = |entry: &fs::DirEntry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // リンクの先は、別の場所かもしれない。
        name.starts_with("capataz-")
            && name.ends_with(SUFFIX)
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
    };
    let folders = fs::read_dir(temporary).into_iter().flatten().flatten();
    for folder in folders.filter(is_ours).map(|entry| entry.path()) {
        for copy in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let made = copy.metadata().and_then(|metadata| metadata.modified());
            if made.is_ok_and(|made| now.duration_since(made).is_ok_and(|age| age > KEEP)) {
                let _ = fs::remove_file(copy.path());
            }
        }
        // 残っているものがあれば失敗する。
        let _ = fs::remove_dir(&folder);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use ruzstd::encoding::{CompressionLevel, compress_to_vec};

    use super::*;

    fn compress(path: &Path, text: &str) {
        let bytes = compress_to_vec(text.as_bytes(), CompressionLevel::Fastest);
        fs::write(path, bytes).unwrap();
    }

    fn private(dir: &Path) -> PathBuf {
        let folder = dir.join("copies");
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        folder
    }

    #[test]
    fn a_folder_others_can_use_is_not_private() {
        let dir = tempfile::tempdir().unwrap();
        let folder = private(dir.path());
        assert!(is_private(&folder));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&folder, &link).unwrap();
        assert!(!is_private(&link));
        for mode in [0o750, 0o701] {
            fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
            assert!(!is_private(&folder), "{mode:o}");
        }
        fs::remove_dir(&folder).unwrap();
        assert!(!is_private(&folder));
    }

    #[test]
    fn a_compressed_log_is_copied_for_reading_only() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("rollout-a.jsonl.zst");
        let folder = private(dir.path());
        let text = "{\"a\":1}\n".repeat(100_000);
        compress(&log, &text);
        assert!(is_compressed(&log));

        let copy = expand_into(&log, &folder, LIMIT).unwrap();
        assert_eq!(copy, folder.join("rollout-a.jsonl"));
        assert_eq!(fs::read_to_string(&copy).unwrap(), text);
        let mode = fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o400);

        // 変わっていなければ、作り直さない。続きが書かれたら、作り直す。
        let made = fs::metadata(&copy).unwrap().modified().unwrap();
        expand_into(&log, &folder, LIMIT).unwrap();
        assert_eq!(fs::metadata(&copy).unwrap().modified().unwrap(), made);
        compress(&log, "new");
        let later = made + Duration::from_secs(1);
        let file = OpenOptions::new().write(true).open(&log).unwrap();
        file.set_modified(later).unwrap();
        expand_into(&log, &folder, LIMIT).unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "new");
    }

    #[test]
    fn a_log_too_large_or_broken_leaves_no_copy() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("a.jsonl.zst");
        let folder = private(dir.path());
        compress(&log, &"a long line of text ".repeat(50_000));
        let error = expand_into(&log, &folder, 999_999).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
        assert!(!folder.join("a.jsonl").exists());
        let copy = expand_into(&log, &folder, 1_000_000).unwrap();
        fs::remove_file(copy).unwrap();

        let bytes = fs::read(&log).unwrap();
        fs::write(&log, &bytes[..bytes.len() / 2]).unwrap();
        assert!(expand_into(&log, &folder, LIMIT).is_err());
        assert!(!folder.join("a.jsonl").exists());
    }

    #[test]
    fn only_old_copies_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let ours = dir.path().join("capataz-1-expanded");
        let other = dir.path().join("other");
        for folder in [&ours, &other] {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("a.jsonl"), "").unwrap();
        }
        std::os::unix::fs::symlink(&other, dir.path().join("capataz-2-expanded")).unwrap();
        let now = SystemTime::now();
        remove_old(dir.path(), now);
        assert!(ours.join("a.jsonl").exists());
        remove_old(dir.path(), now + KEEP * 2);
        assert!(!ours.exists());
        assert!(other.join("a.jsonl").exists());
    }
}
