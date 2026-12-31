//! 設定と、監視対象外のセッション。1つの JSON ファイルに保存する。

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File, Metadata, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use shoherd_adapters::HarnessHomes;
use shoherd_core::{Harness, MarkColor, Millis, Origin, SoundPreset, Thresholds};

use crate::provider::Maker;

/// アプリのバンドル ID。設定のフォルダの名前にも使う
pub const APP_ID: &str = "app.product.shoherd";
const FILE_NAME: &str = "settings.json";
/// もう一方のプロセスが保存し終わるのを待つ時間。ふつうは数ミリ秒で終わる
const LOCK_WAIT: Duration = Duration::from_secs(2);
const MAX_LISTED_HOURS: u32 = 30 * 24;
/// 一覧に出せる、最も長い期間。設定で延ばしたときのため、一覧に添える記録はこの間残す。
pub const LISTED_AT_MOST: Millis = hours(MAX_LISTED_HOURS);

const fn hours(hours: u32) -> Millis {
    hours as Millis * 60 * 60_000
}

/// メニューバーに出すアイコン。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrayIcon {
    #[default]
    Sheep,
    Dog,
    Penguin,
    Rocket,
    Wave,
    /// AI に作ってもらったもの
    Custom,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub monitoring: bool,
    pub claude_code: bool,
    pub codex: bool,
    /// agy と Antigravity
    pub agy: bool,
    pub grok: bool,
    pub opencode: bool,
    /// セッションを始めたアプリごとの、監視するか
    pub chat_gpt: bool,
    pub antigravity: bool,
    pub t3_code: bool,
    pub orca: bool,
    pub cmux: bool,
    pub herdr: bool,
    /// 一覧に出す、最後に動きがあってからの時間
    pub listed_hours: u32,
    /// ログの場所。空なら自動で見つける
    pub claude_home: Option<PathBuf>,
    pub codex_home: Option<PathBuf>,
    /// 別のアカウントで使う、ログの場所
    pub claude_others: Vec<PathBuf>,
    pub codex_others: Vec<PathBuf>,
    /// コマンドの場所。空なら `PATH` から見つける
    pub claude_command: Option<PathBuf>,
    pub codex_command: Option<PathBuf>,
    pub agy_command: Option<PathBuf>,
    pub grok_command: Option<PathBuf>,
    pub opencode_command: Option<PathBuf>,
    pub stalled_minutes: u32,
    pub orphan_seconds: u32,
    pub repeat_minutes: u32,
    pub cpu_warning: u32,
    pub gpu_warning: u32,
    pub memory_warning_mb: u32,
    pub notify_warnings: bool,
    pub notify_completion: bool,
    /// 許可か答えを待って止まったとき
    pub notify_waiting: bool,
    pub completion_sound: bool,
    /// はじめから選べる音。標準の音なら `None`
    pub sound_preset: Option<SoundPreset>,
    /// 上の音の代わりに、作った音を鳴らす
    pub use_custom_sound: bool,
    /// 作った音の名前。まだなければ `None`
    pub custom_sound: Option<String>,
    /// 効果音を頼む相手。まだ選んでいなければ `None`
    pub sound_maker: Option<Maker>,
    /// `auto` か、画面の言語のコード
    pub language: String,
    pub show_in_dock: bool,
    /// 進行中のセッションがある間、負荷に合わせた速さでメニューバーのアイコンを動かす
    pub tray_animation: bool,
    pub tray_icon: TrayIcon,
    /// 作ったアイコンの名前。まだなければ `None`
    pub custom_icon: Option<String>,
    /// アイコンを頼む相手。まだ選んでいなければ `None`
    pub icon_maker: Option<Maker>,
    /// 新しい版を自動で調べる
    pub check_updates: bool,
    /// MCP でつないだエージェントに、会話とメモリの中身を渡す
    pub share_contents: bool,
    pub welcomed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            monitoring: true,
            claude_code: true,
            codex: true,
            agy: true,
            grok: true,
            opencode: true,
            chat_gpt: true,
            antigravity: true,
            t3_code: true,
            orca: true,
            cmux: true,
            herdr: true,
            listed_hours: 24,
            claude_home: None,
            codex_home: None,
            claude_others: Vec::new(),
            codex_others: Vec::new(),
            claude_command: None,
            codex_command: None,
            agy_command: None,
            grok_command: None,
            opencode_command: None,
            stalled_minutes: 10,
            orphan_seconds: 30,
            repeat_minutes: 15,
            cpu_warning: 80,
            gpu_warning: 50,
            memory_warning_mb: 2048,
            notify_warnings: true,
            notify_completion: true,
            notify_waiting: true,
            completion_sound: true,
            sound_preset: None,
            use_custom_sound: false,
            custom_sound: None,
            sound_maker: None,
            language: "auto".into(),
            show_in_dock: false,
            tray_animation: true,
            tray_icon: TrayIcon::default(),
            custom_icon: None,
            icon_maker: None,
            check_updates: true,
            share_contents: true,
            welcomed: false,
        }
    }
}

impl Settings {
    /// 範囲の外の値を、使える値に直す。
    fn normalized(mut self) -> Self {
        self.listed_hours = self.listed_hours.clamp(1, MAX_LISTED_HOURS);
        self.stalled_minutes = self.stalled_minutes.clamp(1, 120);
        self.orphan_seconds = self.orphan_seconds.clamp(5, 300);
        self.repeat_minutes = self.repeat_minutes.clamp(1, 120);
        self.cpu_warning = self.cpu_warning.clamp(1, 10_000);
        self.gpu_warning = self.gpu_warning.clamp(1, 100);
        self.memory_warning_mb = self.memory_warning_mb.clamp(1, 1_048_576);
        // 相対パスは、起動した場所によって意味が変わる。
        for path in self.single_paths() {
            if path.as_ref().is_some_and(|path| !path.is_absolute()) {
                *path = None;
            }
        }
        for paths in [&mut self.claude_others, &mut self.codex_others] {
            let mut seen = BTreeSet::new();
            paths.retain(|path| path.is_absolute() && seen.insert(path.clone()));
        }
        self
    }

    fn single_paths(&mut self) -> [&mut Option<PathBuf>; 7] {
        [
            &mut self.claude_home,
            &mut self.codex_home,
            &mut self.claude_command,
            &mut self.codex_command,
            &mut self.agy_command,
            &mut self.grok_command,
            &mut self.opencode_command,
        ]
    }

    /// `~` で始まるパスを、`home` の下のパスに直す。
    pub fn expand(&mut self, home: &Path) {
        let expand = |path: &mut PathBuf| {
            if let Ok(rest) = path.strip_prefix("~") {
                *path = home.join(rest);
            }
        };
        self.single_paths().into_iter().flatten().for_each(expand);
        let others = self.claude_others.iter_mut();
        others.chain(&mut self.codex_others).for_each(expand);
    }

    /// 利用者が指定したコマンド。
    pub fn command(&self, harness: Harness) -> Option<&Path> {
        let command = match harness {
            Harness::ClaudeCode => &self.claude_command,
            Harness::Codex => &self.codex_command,
            Harness::Agy => &self.agy_command,
            Harness::Grok => &self.grok_command,
            Harness::OpenCode => &self.opencode_command,
        };
        command.as_deref()
    }

    /// `origin` から始めたセッションを監視するか。
    pub fn watches(&self, origin: Origin) -> bool {
        match origin {
            Origin::ChatGpt => self.chat_gpt,
            Origin::Antigravity => self.antigravity,
            Origin::T3Code => self.t3_code,
            Origin::Orca => self.orca,
            Origin::Cmux => self.cmux,
            Origin::Herdr => self.herdr,
            Origin::VsCode
            | Origin::ClaudeCli
            | Origin::CodexCli
            | Origin::AgyCli
            | Origin::GrokCli
            | Origin::OpenCodeCli
            | Origin::Unknown => true,
        }
    }

    pub fn listed_for(&self) -> Millis {
        hours(self.listed_hours)
    }

    pub fn thresholds(&self) -> Thresholds {
        Thresholds {
            stalled: Millis::from(self.stalled_minutes) * 60_000,
            orphan: Millis::from(self.orphan_seconds) * 1000,
        }
    }

    pub fn repeat_after(&self) -> Millis {
        Millis::from(self.repeat_minutes) * 60_000
    }

    pub fn homes(&self, detected: &HarnessHomes) -> HarnessHomes {
        let mut homes = HarnessHomes {
            claude: self.claude_home.clone().unwrap_or(detected.claude.clone()),
            codex: self.codex_home.clone().unwrap_or(detected.codex.clone()),
            ..detected.clone()
        };
        let claude = self
            .claude_others
            .iter()
            .map(|at| (Harness::ClaudeCode, at));
        let codex = self.codex_others.iter().map(|at| (Harness::Codex, at));
        let others = claude.chain(codex);
        homes.others = others
            .filter(|(harness, at)| homes.main(*harness) != *at)
            .map(|(harness, at)| (harness, at.clone()))
            .collect();
        homes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terminated {
    pub id: String,
    pub at: Millis,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    settings: Settings,
    excluded: BTreeSet<String>,
    colors: BTreeMap<String, MarkColor>,
    terminated: Vec<Terminated>,
    /// 初めて監視した時刻。それより前の完了まで「未確認」にしない
    unread_since: Option<Millis>,
    /// 確認済みの完了の時刻
    seen: BTreeMap<String, Millis>,
    /// 更新して開き直している間だけ残す、更新する前の版
    updated_from: Option<String>,
    /// ログイン時の自動起動を、始めにオンにしたか、利用者が選んだか
    autostart_decided: bool,
}

/// ファイルが置き換わったかを見分ける印。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
    /// 更新時刻の細かさが足りない所でも、置き換わったことが分かるようにする
    #[cfg(unix)]
    number: u64,
}

impl Stamp {
    fn of(metadata: &Metadata) -> Self {
        Self {
            modified: metadata.modified().ok(),
            size: metadata.len(),
            #[cfg(unix)]
            number: std::os::unix::fs::MetadataExt::ino(metadata),
        }
    }
}

/// 設定の読み書き。
///
/// アプリと `shoherd` コマンドが同時に使う。守る条件は specs/Settings.tla に書いてある。
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
    stored: Stored,
    /// `stored` を読み書きしたときの印。読めていなければ `None`
    stamp: Option<Stamp>,
    writable: bool,
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        Self::load(dir, true)
    }

    pub fn open_read_only(dir: &Path) -> Self {
        Self::load(dir, false)
    }

    fn load(dir: &Path, writable: bool) -> Self {
        let mut store = Self {
            path: dir.join(FILE_NAME),
            stored: Stored::default(),
            stamp: None,
            writable,
        };
        store.refresh();
        store
    }

    /// 別のプロセスが保存していれば、読み直す。読めなければ、今の内容を使い続ける。
    pub fn refresh(&mut self) {
        let current = fs::metadata(&self.path).ok();
        let current = current.as_ref().map(Stamp::of);
        if current.is_some() && current == self.stamp {
            return;
        }
        match read(&self.path) {
            Ok((stored, stamp)) => {
                self.stored = stored;
                self.stamp = Some(stamp);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => self.doubt(),
        }
    }

    /// 設定を読めない。会話の中身を渡さないと選んでいたかもしれないので、
    /// 選んだ内容を一度も読めていないなら、渡さない側にする。
    fn doubt(&mut self) {
        if self.stamp.is_none() {
            self.stored.settings.share_contents = false;
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.stored.settings
    }

    pub fn excluded(&self) -> &BTreeSet<String> {
        &self.stored.excluded
    }

    pub fn color(&self, id: &str) -> Option<MarkColor> {
        self.stored.colors.get(id).copied()
    }

    pub fn updated_from(&self) -> Option<&str> {
        self.stored.updated_from.as_deref()
    }

    pub fn set_updated_from(&mut self, version: Option<String>) -> io::Result<()> {
        self.change(|stored| stored.updated_from = version)
    }

    pub fn is_autostart_decided(&self) -> bool {
        self.stored.autostart_decided
    }

    pub fn decide_autostart(&mut self) -> io::Result<()> {
        self.change(|stored| stored.autostart_decided = true)
    }

    pub fn terminated(&self) -> &[Terminated] {
        &self.stored.terminated
    }

    pub fn is_unread(&self, id: &str, finished_at: Millis) -> bool {
        self.stored.unread_since.is_some_and(|at| finished_at > at)
            && self.stored.seen.get(id) != Some(&finished_at)
    }

    /// 初めてなら、ここから後の完了を「未確認」にする。
    pub fn start_unread(&mut self, now: Millis) -> io::Result<()> {
        if self.stored.unread_since.is_some() {
            return Ok(());
        }
        self.change(|stored| stored.unread_since = Some(now))
    }

    /// 前から終わっていたものが一覧に出ても、「未確認」にしない。
    pub fn skip_unread_before(&mut self, at: Millis) -> io::Result<()> {
        self.change(|stored| stored.unread_since = stored.unread_since.max(Some(at)))
    }

    /// 完了を確認済みにする。設定を変えて一覧に戻ることがあるので、記録は古くなるまで残す。
    pub fn mark_seen(&mut self, seen: &[(&str, Millis)], now: Millis) -> io::Result<()> {
        self.change(|stored| {
            stored.seen.retain(|_, at| now - *at < LISTED_AT_MOST);
            let seen = seen.iter().map(|(id, at)| ((*id).to_owned(), *at));
            stored.seen.extend(seen);
        })
    }

    pub fn update_settings(&mut self, settings: Settings) -> io::Result<()> {
        self.change(|stored| stored.settings = settings.normalized())
    }

    pub fn set_excluded(&mut self, ids: &[String], excluded: bool) -> io::Result<()> {
        self.change(|stored| {
            for id in ids {
                if excluded {
                    stored.excluded.insert(id.clone());
                } else {
                    stored.excluded.remove(id);
                }
            }
        })
    }

    /// `None` で印を外す。
    pub fn set_color(&mut self, id: &str, color: Option<MarkColor>) -> io::Result<()> {
        self.change(|stored| {
            match color {
                Some(color) => stored.colors.insert(id.to_owned(), color),
                None => stored.colors.remove(id),
            };
        })
    }

    pub fn mark_terminated(&mut self, id: &str, at: Millis) -> io::Result<()> {
        self.change(|stored| {
            stored
                .terminated
                .retain(|mark| mark.id != id && at - mark.at < LISTED_AT_MOST);
            stored.terminated.push(Terminated { id: id.into(), at });
        })
    }

    /// 保存できなかったときは変更を取り消し、画面と保存内容を食い違わせない。
    fn change(&mut self, change: impl FnOnce(&mut Stored)) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let _lock = hold(&self.path.with_extension("json.lock"), LOCK_WAIT)?;
        let mut is_lost = false;
        // 覚えている内容を変えて書くと、別のプロセスが保存したものを消してしまう。
        match read(&self.path) {
            Ok((stored, stamp)) => {
                self.stored = stored;
                self.stamp = Some(stamp);
            }
            Err(error) if is_broken(&error) => {
                // 壊れた内容は、残しておく。動かすと、書き直す前に止まったときに、
                // 設定がまだないように見えて、始めの設定に戻ってしまう。
                fs::copy(&self.path, self.path.with_extension("json.broken"))?;
                self.doubt();
                is_lost = true;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut next = self.stored.clone();
        change(&mut next);
        if is_lost || next != self.stored {
            write_json(&self.path, &next)?;
            self.stored = next;
            self.stamp = fs::metadata(&self.path).ok().as_ref().map(Stamp::of);
        }
        Ok(())
    }
}

/// `path` のファイルにかける、プロセスの間の鍵。捨てるか、プロセスが終わると外れる。
///
/// 鍵のファイルは、ほかのプロセスが待っているかもしれないので消さない。
pub(crate) fn hold(path: &Path, wait: Duration) -> io::Result<File> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if started.elapsed() < wait => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::TimedOut.into()),
            // 鍵を使えないファイルシステムでも、保存はできるようにする。
            Err(TryLockError::Error(_)) => return Ok(file),
        }
    }
}

fn is_broken(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
    )
}

/// 読んだ内容と、その印。印は、読んだのと同じファイルから取る。
fn read(path: &Path) -> io::Result<(Stored, Stamp)> {
    let mut file = File::open(path)?;
    let stamp = Stamp::of(&file.metadata()?);
    let mut text = Vec::new();
    file.read_to_end(&mut text)?;
    let mut stored: Stored = serde_json::from_slice(&text)?;
    stored.settings = stored.settings.normalized();
    Ok((stored, stamp))
}

/// 設定のフォルダに書く。
pub fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    // 書いている途中で止まっても、前の内容が残るようにする。
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&temporary, path)
}

/// 設定を置くフォルダ。
pub fn config_dir() -> io::Result<PathBuf> {
    let home = env::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cannot find the home directory"))?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library/Application Support").join(APP_ID));
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    Ok(base.join("shoherd"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("new/dir"));
        store
            .set_excluded(&["codex:a".into(), "codex:b".into()], true)
            .unwrap();
        store.set_excluded(&["codex:a".into()], false).unwrap();
        store
            .update_settings(Settings {
                stalled_minutes: 9999,
                claude_home: Some("relative".into()),
                ..Settings::default()
            })
            .unwrap();
        store.mark_terminated("codex:c", 5).unwrap();
        for id in ["codex:a", "codex:b"] {
            store.set_color(id, Some(MarkColor::Red)).unwrap();
        }
        store.set_color("codex:a", Some(MarkColor::Blue)).unwrap();
        store.set_color("codex:b", None).unwrap();

        let store = Store::open(&dir.path().join("new/dir"));
        assert_eq!(store.excluded().iter().collect::<Vec<_>>(), ["codex:b"]);
        assert_eq!(store.settings().stalled_minutes, 120);
        assert_eq!(store.settings().claude_home, None);
        assert_eq!(store.terminated().len(), 1);
        assert_eq!(store.color("codex:a"), Some(MarkColor::Blue));
        assert_eq!(store.color("codex:b"), None);
    }

    #[test]
    fn a_completion_is_unread_until_it_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path());
        assert!(!store.is_unread("a", 20));
        store.start_unread(10).unwrap();
        store.start_unread(30).unwrap();
        assert!(!store.is_unread("a", 5));
        assert!(store.is_unread("a", 20));
        store.mark_seen(&[("a", 20)], 30).unwrap();

        let mut store = Store::open(dir.path());
        assert!(!store.is_unread("a", 20));
        assert!(store.is_unread("a", 40));
        store.mark_seen(&[("b", 25)], 50).unwrap();
        assert!(!store.is_unread("a", 20));
        store.mark_seen(&[], 20 + LISTED_AT_MOST).unwrap();
        assert_eq!(store.stored.seen.keys().collect::<Vec<_>>(), ["b"]);

        store.skip_unread_before(40).unwrap();
        store.skip_unread_before(30).unwrap();
        assert!(!store.is_unread("a", 40) && store.is_unread("a", 41));
    }

    #[test]
    fn broken_file_is_kept_aside_and_defaults_are_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        fs::write(&path, "{broken").unwrap();

        // 「中身を渡さない」を選んでいたかどうかは、もう分からない。
        let defaults = Settings {
            share_contents: false,
            ..Settings::default()
        };
        // CLI は壊れたファイルにも触らない。
        let store = Store::open_read_only(dir.path());
        assert_eq!(store.settings(), &defaults);
        assert!(path.exists());

        // 何も変えない保存でも書き直す。次に開いたときに、渡す側へ戻らない。
        let mut store = Store::open(dir.path());
        assert_eq!(store.settings(), &defaults);
        store.set_excluded(&["a".into()], false).unwrap();
        assert_eq!(Store::open(dir.path()).settings(), &defaults);
        store.set_excluded(&["a".into()], true).unwrap();
        let next = Store::open(dir.path());
        assert!(next.excluded().contains("a"));
        assert_eq!(next.settings(), &defaults);
        let kept = fs::read_to_string(dir.path().join("settings.json.broken"));
        assert_eq!(kept.unwrap(), "{broken");
    }

    /// specs/Settings.tla の NothingIsLost と AppCatchesUp。
    #[test]
    fn changes_from_two_processes_are_all_kept() {
        const EACH: usize = 40;
        let dir = tempfile::tempdir().unwrap();
        let mut app = Store::open(dir.path());
        app.start_unread(1).unwrap();
        // 別々に開いたファイルには、同じプロセスの中でも、別のプロセスと同じように鍵がかかる。
        thread::scope(|scope| {
            for writer in ["app", "command", "another"] {
                let mut store = Store::open(dir.path());
                scope.spawn(move || {
                    for number in 0..EACH {
                        let id = format!("{writer}:{number}");
                        store.set_excluded(&[id], true).unwrap();
                    }
                });
            }
        });
        assert!(app.excluded().is_empty());
        app.refresh();
        assert_eq!(app.excluded().len(), 3 * EACH);

        // 覚えている内容が古いままでも、相手の変更を消さない。
        let mut command = Store::open(dir.path());
        let settings = Settings {
            codex: false,
            ..Settings::default()
        };
        app.update_settings(settings).unwrap();
        command.set_color("a", Some(MarkColor::Blue)).unwrap();
        assert!(!command.settings().codex);
        app.refresh();
        assert_eq!(app.color("a"), Some(MarkColor::Blue));
    }

    #[test]
    fn a_deleted_file_is_written_again_with_what_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path());
        store.set_excluded(&["a".into()], true).unwrap();
        fs::remove_file(dir.path().join(FILE_NAME)).unwrap();
        store.refresh();
        assert!(store.excluded().contains("a"));
        store.set_excluded(&["b".into()], true).unwrap();
        assert_eq!(Store::open(dir.path()).excluded().len(), 2);
    }

    #[test]
    fn a_file_broken_while_open_does_not_lose_or_loosen_the_choice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        // ファイルができる前に開いたので、本人の選択をまだ知らない。
        let mut early = Store::open(dir.path());
        let mut app = Store::open(dir.path());
        app.update_settings(Settings {
            codex: false,
            ..Settings::default()
        })
        .unwrap();
        fs::write(&path, "{broken").unwrap();
        early.set_excluded(&["a".into()], false).unwrap();
        assert!(!Store::open(dir.path()).settings().share_contents);

        // 一度読めていれば、その内容で書き直す。
        app.refresh();
        assert!(!app.settings().share_contents);
        fs::write(&path, "{broken").unwrap();
        app.set_excluded(&["a".into()], true).unwrap();
        let next = Store::open(dir.path());
        assert!(!next.settings().share_contents);
        assert!(next.excluded().contains("a"));
    }

    #[test]
    fn a_store_gives_up_when_the_lock_is_never_released() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let held = hold(&path, Duration::ZERO).unwrap();
        let refused = hold(&path, Duration::from_millis(20)).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::TimedOut);
        drop(held);
        // 並んで動く別のテストが子プロセスを作る一瞬、鍵はそちらにも残る。
        hold(&path, Duration::from_secs(5)).unwrap();
    }

    /// 次のテストが、別のプロセスとして動かす。
    #[test]
    #[ignore = "鍵を持ったまま止められるのを待つ"]
    fn hold_the_lock() {
        let Some(path) = env::var_os("SHOHERD_TEST_LOCK").map(PathBuf::from) else {
            return;
        };
        let _lock = hold(&path, LOCK_WAIT).unwrap();
        fs::write(path.with_extension("held"), "").unwrap();
        thread::sleep(Duration::from_secs(60));
    }

    /// specs/Settings.tla の LockIsHeldByAWriter。
    #[test]
    fn a_killed_process_does_not_leave_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut holder = std::process::Command::new(env::current_exe().unwrap())
            .args(["--ignored", "--exact", "settings::tests::hold_the_lock"])
            .env("SHOHERD_TEST_LOCK", &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while !path.with_extension("held").exists() {
            assert!(started.elapsed() < Duration::from_secs(30), "鍵を持たない");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(hold(&path, Duration::ZERO).is_err());
        holder.kill().unwrap();
        holder.wait().unwrap();
        hold(&path, Duration::ZERO).unwrap();
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"settings":{"codex":false,"future":1},"future":[]}"#,
        )
        .unwrap();
        let store = Store::open(dir.path());
        assert!(!store.settings().codex);
        assert!(store.settings().claude_code);
    }

    #[test]
    fn read_only_store_refuses_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_only(dir.path());
        assert!(store.set_excluded(&["a".into()], true).is_err());
        assert!(store.excluded().is_empty());
        assert!(!dir.path().join(FILE_NAME).exists());
    }

    #[test]
    fn old_termination_marks_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path());
        store.mark_terminated("a", 0).unwrap();
        store.mark_terminated("b", LISTED_AT_MOST).unwrap();
        assert_eq!(store.terminated().len(), 1);
        assert_eq!(store.terminated()[0].id, "b");
    }
}
