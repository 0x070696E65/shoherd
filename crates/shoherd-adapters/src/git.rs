//! 作業ツリーの場所とリポジトリ名。Git のコマンドは使わず、`.git` だけを見る。

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub root: PathBuf,
    /// 元のリポジトリの場所。`git worktree` で作った所でなければ、`root` と同じ
    pub main: PathBuf,
    /// 元のリポジトリの名前。別の作業ツリーでも同じになる
    pub repository: String,
}

/// `path` を含む作業ツリー。`path` がすでに消えていても、残っている親から探す。
pub fn worktree_of(path: &Path) -> Option<Worktree> {
    let existing = path.ancestors().find(|path| path.is_dir())?;
    let start = existing.canonicalize().ok()?;
    let root = start
        .ancestors()
        .find(|dir| dir.join(".git").exists())?
        .to_owned();
    let main = main_repository(&root.join(".git")).unwrap_or_else(|| root.clone());
    Some(Worktree {
        repository: name_of(&main)?,
        root,
        main,
    })
}

/// `git worktree` で、ほかのリポジトリから作った場所か。
pub(crate) fn is_linked_worktree(path: &Path) -> bool {
    main_repository(&path.join(".git")).is_some()
}

/// `git worktree` で作った場所では、`.git` は元のリポジトリを指すファイルになる。
fn main_repository(dot_git: &Path) -> Option<PathBuf> {
    if dot_git.is_dir() {
        return None;
    }
    let text = fs::read_to_string(dot_git).ok()?;
    let target = Path::new(text.trim().strip_prefix("gitdir:")?.trim()).to_owned();
    let worktrees = target.parent()?;
    if worktrees.file_name()? != "worktrees" {
        return None;
    }
    let git_dir = worktrees.parent()?;
    if git_dir.file_name()? == ".git" {
        return Some(git_dir.parent()?.to_owned());
    }
    // ベアリポジトリ（`app.git/worktrees/…`）から作った作業ツリー。
    Some(git_dir.with_extension(""))
}

pub fn name_of(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_worktree_keeps_the_repository_name() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::create_dir_all(base.join("app/.git/worktrees/review")).unwrap();
        fs::create_dir_all(base.join("app/src")).unwrap();
        fs::create_dir_all(base.join("review/src")).unwrap();
        fs::write(
            base.join("review/.git"),
            format!(
                "gitdir: {}\n",
                base.join("app/.git/worktrees/review").display()
            ),
        )
        .unwrap();

        let main = worktree_of(&base.join("app/src/deleted/a.ts")).unwrap();
        assert_eq!(main.root, base.join("app"));
        assert_eq!(main.repository, "app");
        let linked = worktree_of(&base.join("review/src")).unwrap();
        assert_eq!(linked.root, base.join("review"));
        assert_eq!(linked.repository, "app");
    }

    #[test]
    fn submodule_is_its_own_repository() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::create_dir_all(base.join("app/lib")).unwrap();
        fs::write(base.join("app/lib/.git"), "gitdir: ../.git/modules/lib\n").unwrap();
        assert_eq!(
            worktree_of(&base.join("app/lib")).unwrap().repository,
            "lib"
        );
    }
}
