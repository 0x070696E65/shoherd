//! 本物のプロセス、ゴミ箱、アプリに触れない実行部品。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use capataz_adapters::{ProcessInfo, ProcessSource, ProcessTable};
use capataz_core::{Harness, Machine, Millis};
use capataz_service::{
    Agent, AskError, Desktop, Destination, FolderPrompt, Opener, Signals, Trash, Tray,
};
use serde_json::Value;

/// 起きたことの記録と、次に起こすこと。
#[derive(Default)]
pub struct State {
    pub processes: HashMap<u32, ProcessInfo>,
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
    pub autostart: bool,
    /// 最後に出した、フォルダを選ぶ画面
    pub folder_prompt: Option<FolderPrompt>,
    /// 次に選ぶフォルダ。なければ取り消す
    pub picked: Option<PathBuf>,
    pub tray: Option<Tray>,
    /// 手前にあるアプリ
    pub frontmost: Option<String>,
}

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

    fn machine(&self) -> Machine {
        Machine {
            cores: 10,
            memory: 32 << 30,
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
    fn is_available(&self, harness: Harness) -> bool {
        harness == Harness::ClaudeCode
    }

    fn ask(&self, _: Harness, prompt: &str, _: &Value) -> Result<Value, AskError> {
        let mut state = self.state();
        state.asked.push(prompt.into());
        state.answer.clone().ok_or(AskError::Failed)
    }
}

impl Desktop for Fake {
    fn autostart(&self) -> io::Result<bool> {
        Ok(self.state().autostart)
    }

    fn set_autostart(&self, enabled: bool) -> io::Result<()> {
        self.state().autostart = enabled;
        Ok(())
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

    fn pick_folder(&self, prompt: &FolderPrompt) -> io::Result<Option<PathBuf>> {
        let mut state = self.state();
        state.folder_prompt = Some(prompt.clone());
        Ok(state.picked.take())
    }

    /// ChatGPT だけが入っている PC のふりをする。
    fn app_icon(&self, bundle_id: &str) -> Option<Vec<u8>> {
        let png = include_bytes!("../../../apps/desktop/src-tauri/icons/32x32.png");
        (bundle_id == "com.openai.codex").then(|| png.to_vec())
    }
}
