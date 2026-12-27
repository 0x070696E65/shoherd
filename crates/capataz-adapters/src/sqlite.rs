//! ほかのアプリの SQLite を、相手のファイルに何も書かずに読む。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::{Connection, OpenFlags};

/// 内容が変わったかを見分ける印。本体と `-wal` の更新時刻
pub type Stamp = [Option<SystemTime>; 2];

pub fn stamp(path: &Path) -> Stamp {
    let modified = |path: &Path| fs::metadata(path).and_then(|file| file.modified()).ok();
    [modified(path), modified(&with_suffix(path, "-wal"))]
}

/// 持ち主のアプリが開いている間だけある2つのファイルが、そろっているか。
pub fn is_open(path: &Path) -> bool {
    with_suffix(path, "-wal").exists() && with_suffix(path, "-shm").exists()
}

/// 開いている DB を読む。
///
/// 2つのファイルがないと、読み取り専用で開いても SQLite が相手のフォルダに作ってしまう。
/// 先に `is_open` で確かめること。
pub fn read_open<T>(
    path: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    // 読むだけでも、SQLite は `-shm` に読み取り中の印を書く。それも書かせない。
    let db = connect(path, "mode=ro&readonly_shm=1")?;
    db.busy_timeout(Duration::from_millis(100))?;
    // 問い合わせの間に書き込まれても、同じ時点の内容を読む。
    let db = db.unchecked_transaction()?;
    read(&db)
}

/// 開いていても、終了した後でも読む。
pub fn read_any<T>(
    path: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    if is_open(path) {
        return read_open(path, read);
    }
    let wal = with_suffix(path, "-wal");
    let before = stamp(path);
    // 残った `-wal` には、本体にまだない変更が入っている。
    let is_settled = || !wal.exists() && stamp(path) == before;
    if is_settled() {
        // だれも書かないものとして、ほかのファイルに触れずに読む。
        let found = read(&connect(path, "immutable=1")?)?;
        if is_settled() {
            return Ok(found);
        }
    }
    Err(rusqlite::Error::ToSqlConversionFailure(Box::new(
        io::Error::from(io::ErrorKind::ResourceBusy),
    )))
}

fn connect(path: &Path, options: &str) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    let mut uri = String::from("file:");
    for byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
            uri.push(char::from(*byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    Connection::open_with_flags(format!("{uri}?{options}"), flags)
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_read_while_open_and_after_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("空白 と?.db");
        let count = |db: &Connection| db.query_row("SELECT count(*) FROM t", [], |row| row.get(0));
        let read = || read_any::<i64>(&path, count);
        let files = || fs::read_dir(dir.path()).unwrap().count();
        assert!(read().is_err());
        assert_eq!(files(), 0);

        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (a); INSERT INTO t VALUES (1)")
            .unwrap();
        assert_eq!(read().unwrap(), 1);
        drop(db);
        assert_eq!(files(), 1);
        assert_eq!(read().unwrap(), 1);
        assert_eq!(files(), 1);

        // 異常終了で `-wal` だけが残っていれば、古い内容を今のものとして返さない。
        fs::write(with_suffix(&path, "-wal"), "x").unwrap();
        assert!(read().is_err());
    }
}
