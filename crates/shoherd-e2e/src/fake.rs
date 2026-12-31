//! 本物のプロセス、ゴミ箱、アプリに触れない実行部品。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};
use shoherd_adapters::{
    Moment, ProcessInfo, ProcessPlace, ProcessSource, ProcessTable, Resolver, TrafficSource,
};
use shoherd_core::{Harness, Machine, Millis, Origin};
use shoherd_service::{
    Agent, Answer, AskError, Choice, Desktop, Destination, Effort, Error, Inspection, LoginRun,
    Model, Offer, Opener, Order, PathPrompt, Signals, Tool, Trash, Tray, Updater,
};

/// 起きたことの記録と、次に起こすこと。
#[derive(Default)]
pub struct State {
    pub processes: HashMap<u32, ProcessInfo>,
    /// プロセスの作業フォルダと実行ファイル
    pub places: Vec<ProcessPlace>,
    /// SIGTERM では終わらないプロセス
    pub stubborn: HashSet<u32>,
    /// 権限がなく、シグナルを送れないプロセス
    pub protected: HashSet<u32>,
    /// 送られたシグナル（PID と、SIGKILL か）
    pub signals: Vec<(u32, bool)>,
    /// シグナルが届いた直後に起きること
    pub after_signal: Option<Hook>,
    pub trashed: Vec<PathBuf>,
    /// ゴミ箱に移せないもの
    pub untrashable: HashSet<PathBuf>,
    pub after_trash: Option<Hook>,
    /// 完全に消した OpenCode の会話
    pub forgotten: Vec<String>,
    pub cannot_forget: bool,
    pub opened: Vec<Destination>,
    /// アプリを開けない環境（Linux など）か
    pub cannot_open: bool,
    pub notified: Vec<(String, String)>,
    pub sounds: usize,
    /// 最後に鳴らしたファイル。標準の音なら `None`
    pub sound_file: Option<PathBuf>,
    /// AI に頼んだ文と、次に返す答え（なければ失敗する）
    pub asked: Vec<String>,
    pub answer: Option<Value>,
    /// 最後に頼んだツールとモデル
    pub asked_to: Option<(Tool, Choice)>,
    /// ログインを始めたツールと、待っているものの数
    pub logins: Vec<Tool>,
    pub waiting_logins: usize,
    /// 貼り付けられたコード
    pub login_codes: Vec<String>,
    /// ブラウザでのログインが終わったか。`Some(false)` は失敗
    pub login_result: Option<bool>,
    /// MCP に登録したツールと、登録したか（外したなら `false`）
    pub registered: Vec<(Harness, bool)>,
    pub cannot_register: bool,
    /// 登録も解除もできないアカウント
    pub cannot_register_in: Option<PathBuf>,
    pub autostart: bool,
    /// ログイン時の自動起動を登録できない
    pub cannot_autostart: bool,
    /// 「アプリケーション」フォルダの外にある
    pub is_misplaced: bool,
    /// 最後に出した、フォルダを選ぶ画面
    pub path_prompt: Option<PathPrompt>,
    /// 次に選ぶフォルダ。なければ取り消す
    pub picked: Option<PathBuf>,
    pub tray: Option<Tray>,
    /// アプリのメニューの言語
    pub language: String,
    /// 手前にあるアプリ
    pub frontmost: Option<String>,
    /// まだ取り出されていない通信
    pub traffic: Vec<Moment>,
    pub is_measuring: bool,
    /// 名前と、その IP アドレス
    pub hosts: Vec<(String, IpAddr)>,
    pub updates: Updates,
    /// 始めは入っていないツールとアプリも、入っている
    pub has_all: bool,
}

/// 配布元と、アプリの入れ替え。
#[derive(Default)]
pub struct Updates {
    /// 配布元にある版。なければ、今の版が最新
    pub server: Option<String>,
    pub is_offline: bool,
    /// 調べた回数
    pub checks: usize,
    /// 調べた答えが届く前に起きること
    pub during_check: Option<Event>,
    /// 入れ替えが、42% で止まっている
    pub is_stuck: bool,
    /// 入れ替えている途中に起きること
    pub during_install: Option<Event>,
    pub cannot_install: bool,
    /// 入れ替えた版
    pub installed: Vec<String>,
    pub restarts: usize,
    /// 開き直して、動いている版
    pub running: Option<String>,
}

/// アプリの実行ファイル。
pub const PROGRAM: &str = "shoherd-desktop";

type Event = Box<dyn FnOnce() + Send>;

type Hook = Box<dyn FnOnce(&mut State) + Send>;

/// `root` の中だけで動く偽物。
#[derive(Clone)]
pub struct Fake {
    root: PathBuf,
    state: Arc<Mutex<State>>,
}

impl Fake {
    pub fn new(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        // 一時フォルダの外を指していたら、本物のデータかもしれないので動かさない。
        if !root.starts_with(std::env::temp_dir().canonicalize()?) {
            return Err(io::Error::other("一時フォルダの中ではありません"));
        }
        Ok(Self {
            root,
            state: Arc::default(),
        })
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn start(&self, pid: u32, parent: u32, started_at: Millis, command: &[&str]) {
        let process = ProcessInfo {
            pid,
            parent: Some(parent),
            group: Some(pid),
            started_at,
            name: command[0].rsplit('/').next().unwrap_or_default().into(),
            args: command.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: None,
            cpu: 4.0,
            gpu: 0.0,
            memory: 200 << 20,
            conversations: Vec::new(),
        };
        self.state().processes.insert(pid, process);
    }
}

impl State {
    /// 終わったプロセスの子は、本物と同じく PID 1 の子になる。
    pub fn exit(&mut self, pid: u32) {
        self.processes.remove(&pid);
        for process in self.processes.values_mut() {
            if process.parent == Some(pid) {
                process.parent = Some(1);
            }
        }
    }
}

impl ProcessSource for Fake {
    fn list(&mut self) -> Option<ProcessTable> {
        Some(ProcessTable::new(self.state().processes.values().cloned()))
    }

    fn places(&self) -> Vec<ProcessPlace> {
        self.state().places.clone()
    }

    fn machine(&self) -> Machine {
        Machine {
            cores: 10,
            memory: 32 << 30,
            has_gpu: true,
        }
    }
}

impl Signals for Fake {
    fn send(&self, pid: u32, force: bool) -> io::Result<()> {
        let mut state = self.state();
        if state.protected.contains(&pid) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        state.signals.push((pid, force));
        if force || !state.stubborn.contains(&pid) {
            state.exit(pid);
        }
        if let Some(hook) = state.after_signal.take() {
            hook(&mut state);
        }
        Ok(())
    }
}

impl Trash for Fake {
    /// 一時フォルダの中の `trash/` に移すだけで、何も消さない。
    fn trash(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state();
        assert!(path.starts_with(&self.root), "{}", path.display());
        if state.untrashable.contains(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let trash = self.root.join("trash");
        fs::create_dir_all(&trash)?;
        fs::rename(path, trash.join(state.trashed.len().to_string()))?;
        state.trashed.push(path.to_owned());
        if let Some(hook) = state.after_trash.take() {
            hook(&mut state);
        }
        Ok(())
    }
}

impl Opener for Fake {
    fn open(&self, destination: &Destination) -> io::Result<()> {
        let mut state = self.state();
        if state.cannot_open {
            return Err(io::ErrorKind::Unsupported.into());
        }
        state.opened.push(destination.clone());
        Ok(())
    }
}

impl Agent for Fake {
    fn find(&self, harness: Harness) -> Option<PathBuf> {
        let name = match harness {
            Harness::ClaudeCode => "claude",
            Harness::Codex => "codex",
            Harness::Agy => "agy",
            Harness::Grok if self.state().has_all => "grok",
            Harness::OpenCode if self.state().has_all => "opencode",
            Harness::Grok | Harness::OpenCode => return None,
        };
        Some(self.root.join("work/bin").join(name))
    }

    /// Claude Code と agy は使え、Codex はログインするまで使えず、Grok と OpenCode は入っていない。
    fn inspect(&self, tool: &Tool, is_used: bool) -> Option<Inspection> {
        let model = |id: &str, name: &str, efforts: &[Effort], older| Model {
            id: id.into(),
            name: name.into(),
            efforts: efforts.into(),
            default_effort: efforts.first().copied(),
            older,
            suggested: false,
        };
        let suggested = |model| Model {
            suggested: true,
            ..model
        };
        let (version, signed_in, models) = match tool.harness {
            Harness::Grok if self.state().has_all => ("0.2.93", false, Vec::new()),
            Harness::OpenCode if self.state().has_all => {
                return Some(Inspection {
                    version: Some("2.6.7".into()),
                    ..Inspection::default()
                });
            }
            Harness::Grok | Harness::OpenCode => return None,
            _ if !is_used => ("1.0.0", false, Vec::new()),
            Harness::ClaudeCode => {
                let all = [
                    Effort::Low,
                    Effort::Medium,
                    Effort::High,
                    Effort::Xhigh,
                    Effort::Max,
                ];
                let models = vec![
                    model("claude-opus-5-6", "Opus 5.6", &all, false),
                    suggested(model("claude-sonnet-5-6", "Sonnet 5.6", &all, false)),
                    model("claude-haiku-4-5", "Haiku 4.5", &[], false),
                    model("claude-opus-5-5", "Opus 5.5", &all, true),
                ];
                ("2.1.358", true, models)
            }
            Harness::Codex if tool.home.as_deref().is_some_and(is_signed_in) => {
                let models = vec![suggested(model("gpt-6-luna", "GPT-6 Luna", &[], false))];
                ("0.180.0", true, models)
            }
            Harness::Codex => ("0.180.0", false, Vec::new()),
            Harness::Agy => {
                let all = [Effort::Low, Effort::High];
                let models = vec![
                    suggested(model("gemini-helium", "Gemini Helium", &all, false)),
                    model("gemini-4-hydrogen", "Gemini 4 Hydrogen", &all, false),
                ];
                ("1.6.4", true, models)
            }
        };
        Some(Inspection {
            version: Some(version.into()),
            signed_in: Some(signed_in),
            models,
        })
    }

    fn ask(
        &self,
        tool: &Tool,
        choice: &Choice,
        prompt: &str,
        _: &Value,
    ) -> Result<Answer, AskError> {
        let mut state = self.state();
        state.asked.push(prompt.into());
        state.asked_to = Some((tool.clone(), choice.clone()));
        let value = state.answer.clone().ok_or(AskError::Failed)?;
        Ok(Answer {
            value,
            model: choice.model.clone(),
        })
    }

    fn login(&self, tool: &Tool) -> Option<Box<dyn LoginRun>> {
        self.find(tool.harness)?;
        let mut state = self.state();
        state.logins.push(tool.clone());
        state.waiting_logins += 1;
        Some(Box::new(FakeLogin {
            fake: self.clone(),
            tool: tool.clone(),
        }))
    }

    /// ログインで作ったファイルを消す。なければ失敗する。
    fn logout(&self, tool: &Tool) -> bool {
        let home = tool.home.as_ref();
        let Some(home) = home.filter(|home| home.starts_with(&self.root)) else {
            return false;
        };
        let name = login_file(tool.harness);
        fs::remove_file(home.join(name)).is_ok()
    }

    /// 本物と同じ場所に、同じ形で書く。Claude Code は、同じ名前があると断る。
    fn register(&self, order: &Order) -> bool {
        let mut state = self.state();
        let (tool, program) = (&order.tool, order.program);
        let home = (order.project.map(Path::to_owned)).or_else(|| tool.home.clone());
        let home = home.filter(|home| home.starts_with(&self.root));
        let home = home.filter(|home| state.cannot_register_in.as_ref() != Some(home));
        let Some(home) = home.filter(|_| !state.cannot_register) else {
            return false;
        };
        let file = match tool.harness {
            Harness::ClaudeCode if order.project.is_some() => home.join(".mcp.json"),
            Harness::Codex if order.project.is_some() => home.join(".codex/config.toml"),
            Harness::Grok if order.project.is_some() => home.join(".grok/config.toml"),
            Harness::Agy if order.project.is_some() => home.join(".agents/mcp_config.json"),
            Harness::OpenCode if order.project.is_some() => home.join("opencode.json"),
            Harness::ClaudeCode => home.join(".claude.json"),
            Harness::Codex | Harness::Grok => home.join("config.toml"),
            Harness::Agy => home.join("config/mcp_config.json"),
            Harness::OpenCode => self.root.join("opencode-config/opencode.json"),
        };
        let old = fs::read_to_string(&file).unwrap_or_default();
        if tool.harness == Harness::ClaudeCode && program.is_some() && old.contains("\"shoherd\"") {
            return false;
        }
        let text = match (tool.harness, program) {
            (Harness::Codex | Harness::Grok, Some(program)) => {
                format!("[mcp_servers.shoherd]\ncommand = {program:?}\nargs = [\"mcp\"]\n")
            }
            (Harness::Codex | Harness::Grok, None) => String::new(),
            (Harness::OpenCode, Some(program)) => {
                json!({"mcp": {"servers": {"shoherd": {"command": [program, "mcp"]}}}}).to_string()
            }
            (Harness::OpenCode, None) => return false,
            (_, Some(program)) => {
                json!({"mcpServers": {"shoherd": {"command": program, "args": ["mcp"]}}})
                    .to_string()
            }
            (_, None) => "{}".into(),
        };
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        state.registered.push((tool.harness, program.is_some()));
        true
    }

    /// 偽の DB から、会話の行だけを消す。
    fn forget(&self, _: &Tool, session_id: &str) -> bool {
        let mut state = self.state();
        if state.cannot_forget {
            return false;
        }
        let db = Connection::open(self.root.join("opencode/opencode.db")).unwrap();
        let sql = "DELETE FROM session_v2 WHERE id = ?1 OR parent_id = ?1";
        db.execute(sql, [session_id]).unwrap();
        state.forgotten.push(session_id.to_owned());
        true
    }
}

fn login_file(harness: Harness) -> &'static str {
    match harness {
        Harness::ClaudeCode => ".claude.json",
        _ => "auth.json",
    }
}

fn is_signed_in(home: &Path) -> bool {
    home.join("auth.json").exists()
}

struct FakeLogin {
    fake: Fake,
    tool: Tool,
}

impl LoginRun for FakeLogin {
    /// 本物と同じように、ログインできたら保存先にファイルを作る。
    fn finished(&mut self) -> Option<bool> {
        let result = self.fake.state().login_result.take()?;
        let home = self.tool.home.as_ref().filter(|_| result);
        if let Some(home) = home.filter(|home| home.starts_with(&self.fake.root)) {
            fs::write(home.join(login_file(self.tool.harness)), "{}").unwrap();
        }
        Some(result)
    }

    /// 「good-」で始まるコードなら成功し、「bad-」なら失敗し、ほかは受け付けずに待ち続ける。
    fn enter(&mut self, code: &str) {
        let mut state = self.fake.state();
        state.login_codes.push(code.into());
        state.login_result = match code.split_once('-') {
            Some(("good", _)) => Some(true),
            Some(("bad", _)) => Some(false),
            _ => None,
        };
    }
}

impl Drop for FakeLogin {
    fn drop(&mut self) {
        self.fake.state().waiting_logins -= 1;
    }
}

impl Updater for Fake {
    fn version(&self) -> String {
        let running = self.state().updates.running.clone();
        running.unwrap_or_else(|| "0.1.0".into())
    }

    fn is_supported(&self) -> bool {
        true
    }

    fn check(&self) -> Result<Option<Arc<dyn Offer>>, Error> {
        let (found, during) = {
            let updates = &mut self.state().updates;
            updates.checks += 1;
            let found = (!updates.is_offline).then(|| updates.server.clone());
            (found, updates.during_check.take())
        };
        if let Some(event) = during {
            event();
        }
        let found = found.ok_or_else(|| Error::Failed("offline".into()))?;
        let running = self.version();
        let offer = found.filter(|version| *version != running);
        Ok(offer.map(|version| {
            let fake = self.clone();
            Arc::new(FakeOffer { fake, version }) as Arc<dyn Offer>
        }))
    }

    fn restart(&self) {
        let updates = &mut self.state().updates;
        updates.restarts += 1;
        updates.running = updates.installed.last().cloned();
    }
}

struct FakeOffer {
    fake: Fake,
    version: String,
}

impl Offer for FakeOffer {
    fn version(&self) -> &str {
        &self.version
    }

    fn install(&self, progress: &dyn Fn(u8)) -> Result<(), Error> {
        progress(42);
        let during = self.fake.state().updates.during_install.take();
        if let Some(event) = during {
            event();
        }
        while self.fake.state().updates.is_stuck {
            thread::sleep(Duration::from_millis(10));
        }
        let updates = &mut self.fake.state().updates;
        if updates.cannot_install {
            return Err(Error::Failed("broken".into()));
        }
        updates.installed.push(self.version.clone());
        Ok(())
    }
}

impl TrafficSource for Fake {
    fn start(&self) -> bool {
        let mut state = self.state();
        if !std::mem::replace(&mut state.is_measuring, true) {
            let first = Moment {
                at: crate::world::now() - crate::world::MINUTE,
                is_first: true,
                ..Moment::default()
            };
            state.traffic.insert(0, first);
        }
        true
    }

    fn stop(&self) {
        self.state().is_measuring = false;
    }

    fn take(&self) -> Vec<Moment> {
        std::mem::take(&mut self.state().traffic)
    }
}

impl Resolver for Fake {
    fn addresses(&self, host: &str) -> Vec<IpAddr> {
        let state = self.state();
        let hosts = state.hosts.iter().filter(|(name, _)| name == host);
        hosts.map(|(_, address)| *address).collect()
    }

    fn name(&self, _: IpAddr) -> Option<String> {
        None
    }
}

impl Desktop for Fake {
    fn autostart(&self) -> io::Result<bool> {
        Ok(self.state().autostart)
    }

    fn set_autostart(&self, enabled: bool) -> io::Result<()> {
        let mut state = self.state();
        if state.cannot_autostart {
            return Err(io::Error::other("broken"));
        }
        state.autostart = enabled;
        Ok(())
    }

    fn is_placed(&self) -> bool {
        !self.state().is_misplaced
    }

    fn program(&self) -> Option<PathBuf> {
        (!self.state().is_misplaced).then(|| self.root.join(PROGRAM))
    }

    fn play_sound(&self, file: Option<&Path>) -> io::Result<()> {
        let mut state = self.state();
        state.sounds += 1;
        state.sound_file = file.map(Path::to_owned);
        Ok(())
    }

    fn notify(&self, title: &str, body: &str) -> io::Result<()> {
        self.state().notified.push((title.into(), body.into()));
        Ok(())
    }

    fn frontmost_app(&self) -> Option<String> {
        self.state().frontmost.clone()
    }

    fn show_tray(&self, tray: &Tray) -> io::Result<()> {
        self.state().tray = Some(tray.clone());
        Ok(())
    }

    fn show_language(&self, language: &str) -> io::Result<()> {
        language.clone_into(&mut self.state().language);
        Ok(())
    }

    fn pick_path(&self, prompt: &PathPrompt) -> io::Result<Option<PathBuf>> {
        let mut state = self.state();
        state.path_prompt = Some(prompt.clone());
        Ok(state.picked.take())
    }

    /// 選んだフォルダに、勧められた名前で保存する。
    fn pick_save(&self, name: &str) -> io::Result<Option<PathBuf>> {
        let picked = self.state().picked.take();
        Ok(picked.map(|folder| folder.join(name)))
    }

    /// 始めは、ChatGPT だけが入っている PC のふりをする。
    fn app_icon(&self, bundle_id: &str) -> Option<Vec<u8>> {
        let png = include_bytes!("../../../apps/desktop/src-tauri/icons/32x32.png");
        (bundle_id == "com.openai.codex" || self.state().has_all).then(|| png.to_vec())
    }

    fn has_app(&self, app: Origin) -> bool {
        app == Origin::ChatGpt || self.state().has_all
    }
}
