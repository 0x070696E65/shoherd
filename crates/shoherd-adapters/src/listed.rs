//! 一覧に出したファイルを、後から読む。間に別のファイルへ差し替えられたものは読まない。

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use libc::{O_NOFOLLOW, O_NONBLOCK};

/// 名前や場所が変わっても、同じファイルなら同じになる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListedFile {
    device: u64,
    number: u64,
}

impl ListedFile {
    /// リンクと、ふつうのファイルでないものは断る。
    pub fn find(path: &Path) -> io::Result<Self> {
        Ok(open(path)?.1)
    }

    /// 確かめたものと、読むものを、同じにする。場所から何度も開き直さない。
    pub fn read(self, path: &Path, most: u64) -> io::Result<Vec<u8>> {
        let (file, found) = open(path)?;
        if found != self {
            let message = "the file was replaced after it was listed; list it again";
            return Err(io::Error::new(io::ErrorKind::NotFound, message));
        }
        let mut text = Vec::new();
        let read = file.take(most.saturating_add(1)).read_to_end(&mut text)?;
        if read as u64 > most {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok(text)
    }
}

fn open(path: &Path) -> io::Result<(File, ListedFile)> {
    // パイプに替えられていても、書き手を待って止まらない。
    let flags = O_NOFOLLOW | O_NONBLOCK;
    let mut options = OpenOptions::new();
    let file = options.read(true).custom_flags(flags).open(path)?;
    let about = file.metadata()?;
    if !about.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (device, number) = (about.dev(), about.ino());
    Ok((file, ListedFile { device, number }))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_replaced_file_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let (notes, secret) = (dir.path().join("notes"), dir.path().join("secret"));
        fs::write(&notes, "one").unwrap();
        fs::write(&secret, "secret").unwrap();
        let listed = ListedFile::find(&notes).unwrap();
        fs::write(&notes, "two").unwrap();
        assert_eq!(listed.read(&notes, 3).unwrap(), b"two");
        assert!(listed.read(&notes, 2).is_err());

        assert!(listed.read(&secret, 100).is_err());
        fs::remove_file(&notes).unwrap();
        symlink(&secret, &notes).unwrap();
        assert!(listed.read(&notes, 100).is_err());
        assert!(ListedFile::find(&notes).is_err());
        assert!(ListedFile::find(dir.path()).is_err());
    }

    /// 途中のフォルダを、リンクに替えられた。
    #[test]
    fn a_replaced_folder_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, other) = (dir.path().join("folder"), dir.path().join("other"));
        for one in [&folder, &other] {
            fs::create_dir(one).unwrap();
            fs::write(one.join("notes"), "text").unwrap();
        }
        let listed = ListedFile::find(&folder.join("notes")).unwrap();
        fs::rename(&folder, dir.path().join("moved")).unwrap();
        symlink(&other, &folder).unwrap();
        assert!(listed.read(&folder.join("notes"), 100).is_err());
    }
}
