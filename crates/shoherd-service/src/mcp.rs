//! 設定の「MCP」。各ツールに、ShoHerd を MCP のサーバーとして登録する。
//!
//! 設定を書き換えるのは各ツールのコマンドで、ShoHerd は自分の行を読むだけにする。

use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use serde::Serialize;
use shoherd_adapters::git::worktree_of;
use shoherd_adapters::{McpEntry, mcp_entry, project_mcp_entry};
use shoherd_core::Harness;

use crate::agent::Tool;
use crate::mcp_order::{NAME, Order};
use crate::open::Destination;
use crate::provider::{ALL, is_used};
use crate::resume::quoted;
use crate::service::{Error, PathPrompt, Service, lock};

/// 登録先の候補に出す、最近のプロジェクトの数。
const MAX_PROJECTS: usize = 12;
/// `install.sh` がコマンドを入れる場所。ホームからの相対パス
const COMMAND: &str = ".local/bin/shoherd";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub harness: Harness,
    /// 使うコマンドがあるか
    pub installed: bool,
    pub registered: Registered,
    /// 登録するコマンド。すべてに登録してあれば、外すコマンド。なければ `None`
    pub command: Option<String>,
}

/// 登録してあるアカウント。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Registered {
    All,
    /// 残りのアカウントからは使えない
    Some,
    None,
}

/// 登録する場所と、今の登録。
struct Slot {
    tool: Tool,
    /// 同じ名前の行があるか
    has_entry: bool,
    /// その行で、ShoHerd を使えるか
    is_registered: bool,
}

impl Service {
    /// `project` での、すべてのプロジェクトなら `None` での、今の状態。
    pub fn mcp_tools(&self, project: Option<&Path>) -> Result<Vec<McpTool>, Error> {
        self.check_project(project)?;
        let program = self.ports.desktop.program();
        let tool = |harness| {
            let slots = self.mcp_slots(harness, project);
            let registered = registered(&slots);
            let program = program.as_deref();
            let command = match registered {
                Registered::All => Some(None),
                Registered::Some | Registered::None => program.map(Some),
            };
            McpTool {
                harness,
                installed: self.is_installed(harness),
                registered,
                command: command.and_then(|program| script(&orders(&slots, project, program))),
            }
        };
        Ok(ALL.map(tool).into())
    }

    /// 最近使ったプロジェクト。新しい順に並べる。
    pub fn mcp_projects(&self) -> Vec<PathBuf> {
        let snapshot = self.snapshot();
        let mut sessions: Vec<_> = snapshot.sessions.iter().collect();
        sessions.sort_by_key(|session| Reverse(session.last_io));
        let mut found = Vec::new();
        for session in sessions.iter().filter(|session| !session.has_no_project) {
            let Some(cwd) = &session.cwd else { continue };
            // 作業ツリーは後で消すことが多いので、元のリポジトリに登録する。
            let project = worktree_of(cwd).map_or_else(|| cwd.clone(), |worktree| worktree.main);
            if project.is_dir() && !found.contains(&project) {
                found.push(project);
            }
        }
        found.truncate(MAX_PROJECTS);
        lock(&self.projects).extend(found.iter().cloned());
        found
    }

    /// 登録するプロジェクトを、利用者に選ばせる。
    pub fn pick_mcp_project(&self) -> Result<Option<PathBuf>, Error> {
        let picked = self.ports.desktop.pick_path(&PathPrompt {
            message: self.message("mcp.projectPrompt"),
            choose: self.message("settings.choose"),
            start: self.ports.home.clone().unwrap_or_default(),
            files: false,
        })?;
        lock(&self.projects).extend(picked.clone());
        Ok(picked)
    }

    /// すべてのアカウントか、1つのプロジェクトで、登録するか外し、そのとおりになったかを返す。
    pub fn register_mcp(
        &self,
        harness: Harness,
        project: Option<&Path>,
        registered: bool,
    ) -> Result<bool, Error> {
        self.refuse_if_read_only()?;
        self.check_project(project)?;
        let program = self.ports.desktop.program();
        let program = program.filter(|_| registered);
        if registered && program.is_none() {
            return Err(Error::Misplaced);
        }
        // 同じ設定のファイルを、同時に書き換えさせない。
        let _registering = lock(&self.registering);
        let slots = self.mcp_slots(harness, project);
        for order in orders(&slots, project, program.as_deref()) {
            self.ports.agent.register(&order);
        }
        // コマンドが失敗を伝えないこともあるので、設定を読んで確かめる。
        let slots = self.mcp_slots(harness, project);
        Ok(match registered {
            true => self::registered(&slots) == Registered::All,
            false => !slots.iter().any(|slot| slot.has_entry),
        })
    }

    /// 画面に出しているコマンドを、ターミナルで動かす。結果は、利用者がターミナルで見る。
    pub fn run_mcp_command(&self, harness: Harness, project: Option<&Path>) -> Result<(), Error> {
        self.refuse_if_read_only()?;
        let tools = self.mcp_tools(project)?.into_iter();
        let command = tools
            .filter(|tool| tool.harness == harness)
            .find_map(|tool| tool.command)
            .ok_or(Error::NotFound)?;
        // 何を動かしたかが、結果と一緒に残るようにする。
        let lines = command.lines().map(|line| {
            let shown = quoted(&format!("$ {line}"));
            format!("printf '%s\\n' {shown}\n{line}\n")
        });
        let folder = project.or(self.ports.home.as_deref());
        Ok(self.ports.opener.open(&Destination::Run {
            folder: folder.ok_or(Error::NotFound)?.to_owned(),
            command: vec!["/bin/sh".into(), "-c".into(), lines.collect()],
        })?)
    }

    /// 外すコマンドがないツールの、設定のファイルを開く。
    pub fn open_mcp_config(&self, harness: Harness, project: Option<&Path>) -> Result<(), Error> {
        self.check_project(project)?;
        if harness != Harness::OpenCode {
            return Err(Error::NotFound);
        }
        let whole = self.homes().opencode_config;
        let folder = project.unwrap_or(&whole);
        let mut files = ["opencode.jsonc", "opencode.json"]
            .map(|name| folder.join(name))
            .into_iter();
        let file = files.find(|file| file.is_file()).ok_or(Error::NotFound)?;
        Ok(self.ports.opener.open(&Destination::Text(file))?)
    }

    /// 画面から渡された場所を、そのまま信じない。
    fn check_project(&self, project: Option<&Path>) -> Result<(), Error> {
        let is_known = |path: &Path| lock(&self.projects).contains(path) && path.is_dir();
        match project.is_none_or(is_known) {
            true => Ok(()),
            false => Err(Error::NotFound),
        }
    }

    fn is_installed(&self, harness: Harness) -> bool {
        match self.settings().command(harness) {
            Some(command) => command.is_file(),
            None => self.ports.agent.find(harness).is_some(),
        }
    }

    fn mcp_slots(&self, harness: Harness, project: Option<&Path>) -> Vec<Slot> {
        let homes = self.homes();
        if let Some(project) = project {
            let entry = project_mcp_entry(harness, project, NAME);
            return vec![Slot {
                tool: self.tool(harness, homes.main(harness)),
                has_entry: entry.is_some(),
                is_registered: entry.is_some_and(|entry| self.is_own(&entry)),
            }];
        }
        // ふだん使う場所と、使っている別のアカウントの場所。
        let main = homes.main(harness);
        let others = homes.of(harness).skip(1);
        // 使われていない場所で動かすと、ツールがそこに設定のファイルを作ってしまう。
        let others = others.filter(|path| is_used(harness, path));
        let accounts = std::iter::once(main).chain(others);
        let entry = |account: &Path| {
            let home = self.ports.home.as_deref()?;
            mcp_entry(harness, &homes, home, account, NAME)
        };
        let slot = |account: &Path| {
            let entry = entry(account);
            Slot {
                tool: self.tool(harness, account),
                has_entry: entry.is_some(),
                is_registered: entry.as_ref().is_some_and(is_usable),
            }
        };
        accounts.map(slot).collect()
    }

    /// プロジェクトの設定は、リポジトリと一緒に他人から渡されることがある。
    /// 名前だけが同じ別のコマンドを「登録済み」と出さないように、ShoHerd を動かすものだけを認める。
    fn is_own(&self, entry: &McpEntry) -> bool {
        let [program, argument] = entry.command.as_slice() else {
            return false;
        };
        let real = |path: PathBuf| path.canonicalize().ok();
        let command = self.ports.home.as_ref().map(|home| home.join(COMMAND));
        let own = [self.ports.desktop.program(), command];
        let is_same = |own: PathBuf| real(own).is_some_and(|own| real(program.into()) == Some(own));
        let program_is_own = program == NAME
            || Path::new(program).is_absolute() && own.into_iter().flatten().any(is_same);
        entry.is_on && !entry.has_env && argument == "mcp" && program_is_own
    }
}

fn registered(slots: &[Slot]) -> Registered {
    match slots.iter().filter(|slot| slot.is_registered).count() {
        0 => Registered::None,
        count if count == slots.len() => Registered::All,
        _ => Registered::Some,
    }
}

/// `program` を登録するのに、`None` なら外すのに要るもの。
fn orders<'a>(
    slots: &[Slot],
    project: Option<&'a Path>,
    program: Option<&'a Path>,
) -> Vec<Order<'a>> {
    let mut orders = Vec::new();
    for slot in slots {
        // 利用者が自分で書いた、動く登録は変えない。
        if program.is_some() && slot.is_registered {
            continue;
        }
        let order = |program| Order {
            tool: slot.tool.clone(),
            project,
            program,
        };
        // Claude Code は同じ名前の登録を断り、Grok は止めた印を残すので、先に外す。
        orders.extend(slot.has_entry.then(|| order(None)));
        orders.extend(program.map(|program| order(Some(program))));
    }
    orders
}

/// 1行に1つずつ並べる。
fn script(orders: &[Order]) -> Option<String> {
    let lines: Vec<_> = orders.iter().filter_map(Order::line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// アプリを動かした後などで、コマンドがなくなっていないか。
fn is_usable(entry: &McpEntry) -> bool {
    let program = entry.command.first().map(Path::new);
    entry.is_on && program.is_some_and(|program| !program.is_absolute() || program.is_file())
}
