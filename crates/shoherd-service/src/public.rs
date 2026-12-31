//! `shoherd` コマンドと MCP に公開する操作。
//!
//! 会話、メモリ、フォルダの削除と、プロセスの終了は公開しない。ログイン、設定の変更、更新も同じ。
//! 次の3つで守る。どれか1つを変えても、ほかが止める。
//!
//! 1. ここにない操作は呼べない。`shoherd-cli` では `Service` を使えない（clippy.toml）。
//! 2. `Service` を読み取り専用で作る。
//! 3. ゴミ箱とシグナルの代わりに、いつも断る部品を渡す。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use shoherd_adapters::{HarnessHomes, ProcessSource, read_context};
use shoherd_core::{
    ActionKind, Contents, Context, ContextPart, DiskFolder, DiskReport, DiskView, MarkColor,
    Millis, Progress, Session, Snapshot,
};

use crate::context::Document;
use crate::history::{Archive, History, HistoryFilter, HistoryRow};
use crate::made::MadeView;
use crate::network::{NetworkView, Place};
use crate::open::{OpenWith, Opener};
use crate::refused::Refused;
use crate::service::{Error, Ports, Service};
use crate::settings::Settings;

/// 外に触れる手段。元のツールを開くことだけができる。
pub struct PublicPorts {
    pub opener: Box<dyn Opener>,
    pub now: Box<dyn Fn() -> Millis + Send + Sync>,
    pub home: Option<PathBuf>,
    /// OS の言語（`ja-JP` など）
    pub system_language: String,
}

pub struct PublicApi {
    service: Service,
}

impl PublicApi {
    /// `config` は、アプリと同じ設定のフォルダ。
    pub fn new(
        homes: HarnessHomes,
        config: &Path,
        processes: Box<dyn ProcessSource>,
        ports: PublicPorts,
    ) -> Self {
        let ports = Ports {
            signals: Box::new(Refused),
            trash: Box::new(Refused),
            opener: ports.opener,
            desktop: Box::new(Refused),
            agent: Box::new(Refused),
            updater: Box::new(Refused),
            traffic: Box::new(Refused),
            resolver: Arc::new(Refused),
            now: ports.now,
            grace: Duration::ZERO,
            home: ports.home,
            system_language: ports.system_language,
        };
        Self {
            service: Service::new(homes, config, processes, ports, true),
        }
    }

    /// セッションを調べ直す。CPU の使用率は、前に調べたときとの差から求める。
    pub fn refresh(&self) -> Arc<Snapshot> {
        self.service.survey();
        self.snapshot()
    }

    /// 最後に調べた結果。ほかの操作は、ここにあるセッションにだけできる。
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.service.snapshot()
    }

    pub fn settings(&self) -> Settings {
        self.service.settings()
    }

    /// 監視から外しているセッションの ID。一覧に出なくなった古いものも含む。
    pub fn excluded(&self) -> Vec<String> {
        self.service
            .lock_store()
            .excluded()
            .iter()
            .cloned()
            .collect()
    }

    pub fn session(&self, id: &str) -> Result<Session, Error> {
        self.service.session(id)
    }

    /// 今エージェントに送られている内容の全文。
    pub fn context(&self, id: &str) -> Result<Context, Error> {
        let session = self.service.session(id)?;
        let log = self.service.log_of(&session)?;
        Ok(read_context(session.harness, &log)?)
    }

    /// 新しい順の、すべての通信。`kind` を渡すと、その種類だけにする。
    pub fn network(&self, id: &str, kind: Option<ActionKind>) -> Result<NetworkView, Error> {
        self.service.whole_network(id, kind)
    }

    pub fn network_contents(&self, id: &str, row: &Place) -> Result<Contents, Error> {
        self.service.network_contents(id, row)
    }

    /// エージェントが作ったファイルとフォルダ。
    pub fn session_files(&self, id: &str) -> Result<MadeView, Error> {
        let view = self.service.session_files(id, None)?;
        view.ok_or(Error::NotFound)
    }

    pub fn session_folder(&self, id: &str, path: &Path) -> Result<DiskFolder, Error> {
        self.service.session_folder(id, path)
    }

    /// 保存されているすべての会話を探す。
    pub fn archive(&self) -> Archive {
        self.service.archive()
    }

    pub fn history(&self, archive: &Archive, filter: &HistoryFilter) -> History {
        self.service.history(archive, filter)
    }

    pub fn conversation(&self, archive: &Archive, id: &str) -> Result<HistoryRow, Error> {
        self.service.history_one(archive, id)
    }

    /// `disk` で調べたメモリの、ファイルの中身。
    pub fn memory_text(&self, entry_id: &str, name: &str) -> Result<String, Error> {
        self.service.memory_text(entry_id, name)
    }

    /// 会話履歴、メモリ、ストレージを調べる。
    pub fn disk(&self, view: DiskView) -> DiskReport {
        self.service.measure(view)
    }

    /// ほかのスレッドで `disk` が調べている途中なら、その進み具合。
    pub fn disk_progress(&self, view: DiskView) -> Option<Progress> {
        self.service.disk_report(view).scanning
    }

    /// `disk` で調べた行の、フォルダの中の1段分。
    pub fn disk_folder(&self, entry_id: &str, part: &str) -> Result<DiskFolder, Error> {
        self.service.disk_folder(entry_id, part)
    }

    /// 終わった CLI の会話を、続きから開くフォルダとコマンド。まだ動いているものは `None`
    pub fn resume_command(&self, id: &str) -> Option<(PathBuf, Vec<String>)> {
        let session = self.service.session(id).ok()?;
        let table = self.service.lock_monitor().list_processes()?;
        self.service.resume_command(&session, &table)
    }

    /// 今エージェントに送られている内容の全文を、画面の「コンテキストを開く」と同じ文書にする。
    pub fn context_document(&self, title: Option<&str>, context: &Context) -> Document {
        self.service.document(title, context)
    }

    /// 合計と、項目ごとの量だけを並べた文。
    pub fn context_outline(&self, context: &Context) -> String {
        self.service.context_outline(context)
    }

    /// 1つの項目だけの文書。
    pub fn part_document(&self, part: &ContextPart) -> String {
        self.service.part_document(part)
    }

    /// 元のツールを開く。
    pub fn open_session(&self, id: &str) -> Result<(), Error> {
        self.service.open_session(id)
    }

    /// セッションの作業フォルダを開く。
    pub fn open_workspace(&self, id: &str, with: OpenWith) -> Result<(), Error> {
        self.service.open_workspace(id, with)
    }

    /// 行に色を付ける。`None` で外す。
    pub fn set_color(&self, id: &str, color: Option<MarkColor>) -> Result<(), Error> {
        self.service.lock_store().set_color(id, color)?;
        self.service.survey();
        Ok(())
    }

    /// 監視から外すか、戻す。
    ///
    /// MCP には載せない。エージェントが自分を外すと、利用者が異常に気づけなくなる。
    pub fn set_excluded(&self, ids: &[String], excluded: bool) -> Result<(), Error> {
        self.service.lock_store().set_excluded(ids, excluded)?;
        self.service.survey();
        Ok(())
    }
}
