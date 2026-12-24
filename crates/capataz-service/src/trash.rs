//! OS のゴミ箱。完全に削除する機能は持たない。

use std::io;
use std::path::Path;

/// ゴミ箱に移す処理。テストでは偽物に差し替え、本物は決して使わない。
pub trait Trash: Send + Sync {
    fn trash(&self, path: &Path) -> io::Result<()>;
}

pub struct SystemTrash;

#[cfg(target_os = "macos")]
impl Trash for SystemTrash {
    fn trash(&self, path: &Path) -> io::Result<()> {
        use objc2_foundation::{NSFileManager, NSString, NSURL};
        let text = path.to_str().ok_or(io::ErrorKind::InvalidFilename)?;
        let url = NSURL::fileURLWithPath(&NSString::from_str(text));
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| io::Error::other(error.localizedDescription().to_string()))
    }
}

/// [Freedesktop の仕様](https://specifications.freedesktop.org/trash-spec/latest/)の、
/// ホームのゴミ箱に移す。別のディスクにあるファイルは失敗にする。
#[cfg(target_os = "linux")]
impl Trash for SystemTrash {
    fn trash(&self, path: &Path) -> io::Result<()> {
        use std::fs::{self, OpenOptions};
        use std::io::Write;

        let data = std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".local/share")))
            .ok_or(io::ErrorKind::NotFound)?;
        let (files, infos) = (data.join("Trash/files"), data.join("Trash/info"));
        fs::create_dir_all(&files)?;
        fs::create_dir_all(&infos)?;

        let name = path.file_name().ok_or(io::ErrorKind::InvalidFilename)?;
        let deleted_at = jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%dT%H:%M:%S")
            .to_string();
        for number in 1..10_000 {
            let mut unique = name.to_owned();
            if number > 1 {
                unique.push(format!(".{number}"));
            }
            let target = files.join(&unique);
            if fs::symlink_metadata(&target).is_ok() {
                continue;
            }
            unique.push(".trashinfo");
            let info = infos.join(&unique);
            // 先に情報のファイルを作ることで、名前を確保する。
            let mut file = match OpenOptions::new().write(true).create_new(true).open(&info) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let moved = file
                .write_all(trash_info(path, &deleted_at).as_bytes())
                .and_then(|()| fs::rename(path, &target));
            if moved.is_err() {
                let _ = fs::remove_file(&info);
            }
            return moved;
        }
        Err(io::Error::from(io::ErrorKind::AlreadyExists))
    }
}

#[cfg(all(unix, any(target_os = "linux", test)))]
fn trash_info(path: &Path, deleted_at: &str) -> String {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;

    let mut encoded = String::new();
    for byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            encoded.push(char::from(*byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("[Trash Info]\nPath={encoded}\nDeletionDate={deleted_at}\n")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn trash_info_encodes_the_original_path() {
        assert_eq!(
            trash_info(Path::new("/w/a b%/あ.txt"), "2026-12-24T10:00:00"),
            "[Trash Info]\nPath=/w/a%20b%25/%E3%81%82.txt\nDeletionDate=2026-12-24T10:00:00\n"
        );
    }
}
