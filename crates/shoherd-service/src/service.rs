//! CLI とアプリの入口。監視、設定、操作をまとめて持つ。

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use shoherd_adapters::{
    HarnessHomes, ProcessSource, ProcessTable, Resolver, TrafficSource, detect_log_sources,
    environment_id,
};
use shoherd_core::{
    Alert, Attention, DiskView, Harness, IconDesign, LogSource, MarkColor, Millis, Origin, Session,
    Snapshot, TerminateBlock,
};

use crate::agent::Agent;
use crate::command::unusual;
use crate::design::DesignError;
use crate::disk::Disk;
use crate::icon;
use crate::login::Logins;
use crate::made::MadeReadings;
use crate::monitor::Monitor;
use crate::network::Network;
use crate::notify::Tray;
use crate::open::{Destination, DiskPlace, Link, OpenWith, Opener, link, opened_with, origin_app};
use crate::resume::{self, Resumed};
use crate::settings::{Settings, Store};
use crate::terminate::{Sent, Signals};
use crate::trash::Trash;
use crate::unread::Fronts;
use crate::update::{Updater, Updates};

/// フォルダかファイルを選ぶ画面に出す内容。
#[derive(Debug, Clone)]
pub struct PathPrompt {
    pub message: String,
    pub choose: String,
    /// 最初に開いておく場所
    pub start: PathBuf,
    /// フォルダでなく、ファイルを選ばせる
    pub files: bool,
}

/// デスクトップアプリだけが持つ機能。
pub trait Desktop: Send + Sync {
    fn autostart(&self) -> io::Result<bool>;
    fn set_autostart(&self, enabled: bool) -> io::Result<()>;
    /// ログイン時に起動してよい場所にあるか。ディスクイメージや開発用のフォルダのものは、後でなくなる
    fn is_placed(&self) -> bool;
    /// `shoherd` コマンドとしても動く、アプリの実行ファイル。後でなくなる場所にあれば `None`
    fn program(&self) -> Option<PathBuf>;
    /// 音のファイル。`None` なら標準の音
    fn play_sound(&self, file: Option<&Path>) -> io::Result<()>;
    fn notify(&self, title: &str, body: &str) -> io::Result<()>;
    fn show_tray(&self, tray: &Tray) -> io::Result<()>;
    /// アプリのメニューを、`language`（`ja` など）で出す
    fn show_language(&self, language: &str) -> io::Result<()>;
    /// フォルダかファイルを選ばせ、終わるまで待つ。取り消されたら `None`
    fn pick_path(&self, prompt: &PathPrompt) -> io::Result<Option<PathBuf>>;
    /// ファイルを保存する場所を選ばせ、終わるまで待つ。`name` は始めに入れておく名前。取り消されたら `None`
    fn pick_save(&self, name: &str) -> io::Result<Option<PathBuf>>;
    /// 手前にあるアプリのバンドル ID。分からなければ `None`
    fn frontmost_app(&self) -> Option<String>;
    /// この PC に入っているアプリのアイコン（PNG）。なければ `None`
    fn app_icon(&self, bundle_id: &str) -> Option<Vec<u8>>;
    /// この PC に入っているか
    fn has_app(&self, app: Origin) -> bool;
}

/// 外に影響する処理と時刻。テストではすべて差し替える。
pub struct Ports {
    pub signals: Box<dyn Signals>,
    pub trash: Box<dyn Trash>,
    pub opener: Box<dyn Opener>,
    pub desktop: Box<dyn Desktop>,
    pub agent: Box<dyn Agent>,
    pub updater: Box<dyn Updater>,
    pub traffic: Box<dyn TrafficSource>,
    pub resolver: Arc<dyn Resolver>,
    pub now: Box<dyn Fn() -> Millis + Send + Sync>,
    /// SIGTERM の後、終わるのを待つ時間
    pub grace: Duration,
    pub home: Option<PathBuf>,
    /// OS の言語（`ja-JP` など）
    pub system_language: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "kebab-case")]
pub enum Error {
    /// `SHOHERD_READ_ONLY` が付いているため、削除、終了、ログイン、ログアウトをしない
    ReadOnly,
    /// 対象が見つからない。一覧を開いた後に消えたか、変わっている
    NotFound,
    /// 開発用のエディタが入っていない
    NoEditor,
    Blocked(TerminateBlock),
    Sound(DesignError),
    Icon(DesignError),
    /// ディスクイメージの中など、後でなくなるか、アプリを入れ替えられない場所で動いている
    Misplaced,
    /// 管理者の確認が取れない。確認の窓を閉じたか、パスワードが違った
    Unauthorized,
    Failed(String),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

pub struct Service {
    pub(crate) ports: Ports,
    pub(crate) disk: Disk,
    monitor: Mutex<Monitor>,
    pub(crate) store: Mutex<Store>,
    pub(crate) snapshot: Mutex<Arc<Snapshot>>,
    sent: Mutex<Sent>,
    /// 設定と、作った効果音とアイコンを置くフォルダ
    pub(crate) config: PathBuf,
    pub(crate) creating_sound: Mutex<()>,
    pub(crate) creating_icon: Mutex<()>,
    /// 作って使うことに決めたアイコン
    pub(crate) icon: Mutex<Option<Arc<IconDesign>>>,
    pub(crate) attention: Mutex<Attention>,
    pub(crate) fronts: Mutex<Fronts>,
    pub(crate) drawing_tray: Mutex<()>,
    resumed: Mutex<Resumed>,
    pub(crate) logins: Logins,
    pub(crate) registering: Mutex<()>,
    /// MCP の登録先として、画面に出したか、利用者が選んだプロジェクト
    pub(crate) projects: Mutex<HashSet<PathBuf>>,
    pub(crate) network: Network,
    pub(crate) made: MadeReadings,
    pub(crate) updates: Updates,
    read_only: bool,
    /// 起動した時刻
    pub(crate) launched_at: Millis,
}

/// ほかのスレッドが途中で止まっていても、監視は続ける。
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    pub fn new(
        homes: HarnessHomes,
        config: &Path,
        processes: Box<dyn ProcessSource>,
        ports: Ports,
        read_only: bool,
    ) -> Self {
        Self {
            monitor: Mutex::new(Monitor::new(homes, processes, std::process::id())),
            store: Mutex::new(Store::open(config)),
            snapshot: Mutex::default(),
            sent: Mutex::default(),
            config: config.to_owned(),
            creating_sound: Mutex::default(),
            creating_icon: Mutex::default(),
            icon: Mutex::new(icon::load(config)),
            attention: Mutex::default(),
            fronts: Mutex::default(),
            drawing_tray: Mutex::default(),
            resumed: Mutex::default(),
            logins: Logins::default(),
            registering: Mutex::default(),
            projects: Mutex::default(),
            made: MadeReadings::default(),
            network: Network::new(config, Arc::clone(&ports.resolver)),
            updates: Updates::default(),
            disk: Disk::default(),
            launched_at: (ports.now)(),
            ports,
            read_only,
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// 1回分の監視をし、知らせることがあれば返す。
    ///
    /// 一時停止中は、`asked`（利用者が操作した）か、まだ一覧がないときだけ調べ、何も知らせない。
    #[must_use = "捨てると、起きたことが知らされないまま済んだことになる"]
    pub(crate) fn tick(&self, asked: bool) -> Vec<Alert> {
        // 同時に呼ばれても、古い設定や結果で上書きしないよう、最後まで監視を占有する。
        let mut monitor = self.lock_monitor();
        let store = {
            let mut store = self.lock_store();
            // `shoherd` コマンドが変えたものも反映する。
            store.refresh();
            // 保存できなくても監視は続ける。次の監視でもう一度保存する。
            let _ = store.start_unread((self.ports.now)());
            store.clone()
        };
        let is_paused = !store.settings().monitoring;
        if is_paused {
            self.stop_traffic();
            if !asked && self.snapshot().ready {
                return Vec::new();
            }
        }
        let (snapshot, alerts) = monitor.tick(&store, (self.ports.now)());
        if !is_paused {
            self.record_traffic(&monitor, &snapshot.sessions);
        }
        *lock(&self.snapshot) = Arc::new(snapshot);
        if is_paused {
            monitor.pause();
            return Vec::new();
        }
        alerts
    }

    /// 一覧だけを作り直す。設定も通信の記録も書かず、何も知らせない。
    pub(crate) fn survey(&self) {
        let mut monitor = self.lock_monitor();
        self.lock_store().refresh();
        let (snapshot, _) = monitor.tick(&self.store(), (self.ports.now)());
        *lock(&self.snapshot) = Arc::new(snapshot);
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        lock(&self.snapshot).clone()
    }

    pub fn settings(&self) -> Settings {
        lock(&self.store).settings().clone()
    }

    /// 設定の全体を置き換える。ほかのプロセスが同時に変えることはないので、アプリからだけ呼ぶ。
    pub fn update_settings(&self, mut settings: Settings) -> Result<Settings, Error> {
        if let Some(home) = &self.ports.home {
            settings.expand(home);
        }
        {
            let mut store = self.lock_store();
            let listed_for = store.settings().listed_for();
            if settings.listed_for() > listed_for {
                store.skip_unread_before((self.ports.now)() - listed_for)?;
            }
            store.update_settings(settings)?;
        }
        self.reflect();
        Ok(self.settings())
    }

    pub fn set_excluded(&self, ids: &[String], excluded: bool) -> Result<(), Error> {
        lock(&self.store).set_excluded(ids, excluded)?;
        self.reflect();
        Ok(())
    }

    pub fn set_color(&self, id: &str, color: Option<MarkColor>) -> Result<(), Error> {
        lock(&self.store).set_color(id, color)?;
        self.reflect();
        Ok(())
    }

    pub fn log_sources(&self) -> Vec<LogSource> {
        detect_log_sources(&self.homes())
    }

    /// 会話ログのある場所を、利用者に選ばせる。選んだだけでは、設定は変えない。
    pub fn pick_log_folder(&self, harness: Harness) -> Result<Option<PathBuf>, Error> {
        let homes = self.homes();
        let (current, tool, logs) = match harness {
            Harness::ClaudeCode => (homes.claude, "Claude Code", "projects"),
            Harness::Codex => (homes.codex, "Codex", "sessions"),
            Harness::Agy | Harness::Grok | Harness::OpenCode => return Err(Error::NotFound),
        };
        let start = [Some(current), self.ports.home.clone()];
        let prompt = PathPrompt {
            message: self.message("providers.homeOf").replace("{tool}", tool),
            choose: self.message("settings.choose"),
            start: (start.into_iter().flatten().find(|path| path.is_dir())).unwrap_or_default(),
            files: false,
        };
        let picked = self.ports.desktop.pick_path(&prompt)?;
        // 画面にはログそのもののフォルダを出しているので、そちらを選んでも通じるようにする。
        Ok(picked.map(|path| match path.parent() {
            Some(home) if path.ends_with(logs) && !path.join(logs).is_dir() => home.to_owned(),
            _ => path,
        }))
    }

    /// 元のツールを開き、完了を確認済みにする。どのツールか分からなければ `NotFound`
    pub fn open_session(&self, id: &str) -> Result<(), Error> {
        let session = self.session(id)?;
        let result = self.open_source(&session);
        // 開けないときも、代わりに出す案内で確認できる。ほかに点を消す方法がない。
        self.mark_seen(&[&session]);
        result
    }

    fn open_source(&self, session: &Session) -> Result<(), Error> {
        if let Some(url) = self.session_link(session)
            && self.ports.opener.open(&Destination::Url(url)).is_ok()
        {
            return Ok(());
        }
        // セッションを指せなければ、せめてアプリを前に出す。
        let table = self.lock_monitor().list_processes();
        if session.origin == Origin::Herdr
            && let Some(table) = &table
            && let Some(pid) = session.screen
        {
            // 切り替えられなくても、ターミナルは前に出す。
            let shells = table.ancestors(pid).iter().map(|one| one.pid).collect();
            let _ = self.ports.opener.open(&Destination::HerdrPane(shells));
        }
        match origin_app(session, table.as_ref()) {
            Some(destination) => Ok(self.ports.opener.open(&destination)?),
            None => self.resume(session, &table.ok_or(Error::NotFound)?),
        }
    }

    /// 終わった CLI のセッションを、ターミナルで続きから開く。
    fn resume(&self, session: &Session, table: &ProcessTable) -> Result<(), Error> {
        let (folder, command) = self.resume_command(session, table).ok_or(Error::NotFound)?;
        if !lock(&self.resumed).begin(&session.id, Instant::now()) {
            return Ok(());
        }
        let opened = (self.ports.opener).open(&Destination::Run { folder, command });
        if opened.is_err() {
            lock(&self.resumed).cancel(&session.id);
        }
        Ok(opened?)
    }

    /// 終わった CLI のセッションを、続きから開くフォルダとコマンド。
    pub(crate) fn resume_command(
        &self,
        session: &Session,
        table: &ProcessTable,
    ) -> Option<(PathBuf, Vec<String>)> {
        // 動いているが、tmux の中などでターミナルが分からないもの。
        if opened_with(&session.session_id, table).is_some() {
            return None;
        }
        let home = self.ports.home.as_deref();
        let homes = self.homes();
        let log = self.lock_monitor().logs_of(&session.id).pop();
        let data = match &log {
            Some(log) => homes.holding(session.harness, log),
            None => homes.main(session.harness),
        };
        let data = unusual(session.harness, data, home);
        let settings = self.settings();
        let program = settings.command(session.harness);
        let command = resume::command(session, table, program, data.as_deref());
        let folder = session.cwd.clone().filter(|folder| folder.is_dir());
        Some((folder?, command?))
    }

    /// 元のツールの中で、そのセッションを開くリンク。
    fn session_link(&self, session: &Session) -> Option<String> {
        let id = session.session_id.as_str();
        match session.origin {
            Origin::ChatGpt => Some(link("codex://threads", &[id])),
            Origin::T3Code => {
                let homes = self.homes();
                let mut monitor = self.lock_monitor();
                let (thread, found) = monitor.t3_thread(&homes, id)?;
                let environment = environment_id(&found.home)?;
                Some(link("t3code://threads", &[&environment, thread]))
            }
            Origin::Cmux => {
                let homes = self.homes();
                let surface = self.lock_monitor().cmux_surface(&homes, id)?;
                let ids = [&surface.workspace_id, "surface", &surface.surface_id];
                Some(link("cmux://workspace", &ids))
            }
            _ => None,
        }
    }

    /// セッションの作業フォルダを開く。
    pub fn open_workspace(&self, id: &str, with: OpenWith) -> Result<(), Error> {
        let path = self.session(id)?.cwd.ok_or(Error::NotFound)?;
        self.open_path(&path, with)
    }

    pub fn open_link(&self, link: Link) -> Result<(), Error> {
        let destination = Destination::Url(link.url(self.language()));
        Ok(self.ports.opener.open(&destination)?)
    }

    /// 容量の画面の行が指す場所を開く。
    pub fn open_disk(
        &self,
        view: DiskView,
        entry: &str,
        with: OpenWith,
        place: &DiskPlace,
    ) -> Result<(), Error> {
        let path = self.disk_location(view, entry, place);
        let path = path.ok_or(Error::NotFound)?;
        self.open_path(&path, with)
    }

    pub(crate) fn open_path(&self, path: &Path, with: OpenWith) -> Result<(), Error> {
        if !path.exists() {
            return Err(Error::NotFound);
        }
        let destination = with.destination(path);
        let opened = self.ports.opener.open(&destination);
        opened.map_err(|error| match destination {
            // パスはあるので、開けないのはエディタがないとき。
            Destination::Editor(_) => Error::NoEditor,
            _ => error.into(),
        })
    }

    pub(crate) fn session(&self, id: &str) -> Result<Session, Error> {
        let snapshot = self.snapshot();
        let found = snapshot.sessions.iter().find(|session| session.id == id);
        found.cloned().ok_or(Error::NotFound)
    }

    pub(crate) fn homes(&self) -> HarnessHomes {
        let settings = self.settings();
        settings.homes(self.lock_monitor().detected_homes())
    }

    /// 監視中にほかの操作を待たせないよう、設定は写しを使う。
    pub(crate) fn store(&self) -> Store {
        self.lock_store().clone()
    }

    pub(crate) fn lock_store(&self) -> MutexGuard<'_, Store> {
        lock(&self.store)
    }

    pub(crate) fn lock_monitor(&self) -> MutexGuard<'_, Monitor> {
        lock(&self.monitor)
    }

    pub(crate) fn lock_sent(&self) -> MutexGuard<'_, Sent> {
        lock(&self.sent)
    }

    pub(crate) fn refuse_if_read_only(&self) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        Ok(())
    }
}
