//! 今エージェントに送られている内容を、画面とエディタで見る。

use std::fs;
use std::iter;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use capataz_core::{Context, PartKind};
use capataz_e2e::scenario::{self, AGY, CODEX, Scenario};
use capataz_e2e::world::{World, agy};
use capataz_service::{Destination, Error, Service};

struct Scene {
    world: World,
    service: Service,
    _scenario: Scenario,
    _dir: tempfile::TempDir,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let _scenario = scenario::build(&world);
    let service = world.service("ja", Duration::from_millis(300), false);
    service.step();
    Scene {
        world,
        service,
        _scenario,
        _dir: dir,
    }
}

impl Scene {
    fn context(&self, id: &str) -> Context {
        self.service.context(id, None).unwrap().unwrap().context
    }

    /// 開いたファイルと、その中身。
    fn open(&self, id: &str) -> (PathBuf, String) {
        self.service.open_context(id).unwrap();
        let state = self.world.fake.state();
        let Some(Destination::Text(path)) = state.opened.last() else {
            panic!("エディタで開いていない");
        };
        (path.clone(), fs::read_to_string(path).unwrap())
    }

    fn files(&self) -> usize {
        let folder = self.world.root.join("config/contexts");
        fs::read_dir(folder).map_or(0, Iterator::count)
    }
}

/// 項目の種類と件数。「メッセージ」の次に、その内訳を並べる。
fn counts(context: &Context) -> Vec<(PartKind, usize)> {
    let parts = context.parts.iter();
    let parts = parts.flat_map(|part| iter::once(part).chain(&part.parts));
    parts.map(|part| (part.kind, part.count)).collect()
}

#[test]
fn the_file_has_everything_and_is_removed_at_the_end() {
    let scene = scene();
    let context = scene.context("claude-code:run");
    assert_eq!(
        counts(&context),
        [
            (PartKind::Tools, 2),
            (PartKind::System, 1),
            (PartKind::Instructions, 1),
            (PartKind::Summary, 1),
            (PartKind::Skills, 1),
            (PartKind::Messages, 5),
            (PartKind::Remarks, 1),
            (PartKind::Results, 2),
            (PartKind::Added, 2),
            (PartKind::PastSummaries, 1),
        ]
    );

    let (path, text) = scene.open("claude-code:run");
    assert!(path.ends_with("config/contexts/web-ui-run.md"), "{path:?}");
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode(&path), mode(path.parent().unwrap())),
        (0o600, 0o700),
        "ほかの利用者に読ませない"
    );
    for part in [
        "# 一覧の並べ替えを修正",
        "合計 42k tokens",
        "## 要約",
        "一覧の表示が終わった。",
        "## 過去の要約",
        "一覧の表示を作り始めた。",
        "\n## メッセージ\n\n### 発言\n\n#### あなた",
        "\n### ツールの実行結果\n\n#### Read",
        "\n#### Bash",
        "(5 件)\n  - 発言: ",
        "一覧の並べ替えを直して",
    ] {
        assert!(text.contains(part), "{part} がない");
    }
    assert!(!text.contains("abc123"), "秘密の値を伏せる");
    // 画面では途中までにする結果も、ファイルには全文を書く。
    assert_eq!(text.matches("src/list.ts の行").count(), 500);

    let log = scene.world.claude_log(&scene.world.repo("web-ui"), "run");
    scene.world.reply(&log, "直しました。");
    let (_, text) = scene.open("claude-code:run");
    assert!(text.contains("#### エージェント") && text.contains("直しました。"));
    assert_eq!(scene.files(), 1, "開き直しても、ファイルは増えない");
    scene.service.forget_contexts();
    assert_eq!(scene.files(), 0);
}

#[test]
fn it_is_read_again_only_when_the_log_has_grown() {
    let scene = scene();
    let read = |seen: Option<&str>| scene.service.context("claude-code:run", seen).unwrap();
    let first = read(None).unwrap();
    assert_eq!(read(Some(&first.mark)), None);

    let log = scene.world.claude_log(&scene.world.repo("web-ui"), "run");
    scene.world.reply(&log, "直しました。");
    let second = read(Some(&first.mark)).unwrap();
    assert_ne!(second.context, first.context);
    assert_eq!(read(Some(&second.mark)), None);
}

#[test]
fn agy_and_grok_are_read_in_the_order_they_send() {
    let scene = scene();
    let agy = scene.context(&format!("agy:{AGY}"));
    assert_eq!(
        counts(&agy),
        [
            (PartKind::Tools, 1),
            (PartKind::System, 1),
            (PartKind::Instructions, 1),
            (PartKind::Skills, 1),
            (PartKind::Messages, 2),
            (PartKind::Remarks, 1),
            (PartKind::Results, 1),
        ]
    );
    let (_, text) = scene.open("grok:grok");
    let at = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part} がない"));
    let places = [
        "Grok として動く",
        "表で書く",
        "skills are available",
        "#### あなた",
    ]
    .map(at);
    assert!(places.is_sorted(), "{places:?}");
}

/// agy は、会話ログに書いてから DB を変えるまでに少しかかる。
#[test]
fn a_later_change_in_the_database_is_noticed() {
    let scene = scene();
    let id = format!("agy:{AGY}");
    let first = scene.service.context(&id, None).unwrap().unwrap();
    assert_eq!(scene.service.context(&id, Some(&first.mark)), Ok(None));

    let path = format!("gemini/antigravity-cli/conversations/{AGY}.db");
    let db = rusqlite::Connection::open(scene.world.root.join(path)).unwrap();
    let request = agy::request("<USER_REQUEST>\n比べて\n</USER_REQUEST>", 1);
    db.execute("INSERT INTO gen_metadata VALUES (1, ?)", [request])
        .unwrap();
    let second = scene.service.context(&id, Some(&first.mark)).unwrap();
    assert_ne!(second.unwrap().context, first.context);
}

#[test]
fn what_cannot_be_read_is_said_so() {
    let scene = scene();
    let id = format!("codex:{CODEX}");
    let context = scene.context(&id);
    assert_eq!(
        (context.tokens, context.limit),
        (Some(83_120), Some(272_000))
    );
    let (_, text) = scene.open(&id);
    assert!(text.contains("## 要約\n\n### "));
    assert!(text.contains("暗号化されていて読めません"));
    assert!(text.contains("- ツールの定義: 記録にありません"));

    assert_eq!(
        scene.service.context("codex:none", None),
        Err(Error::NotFound)
    );
    assert_eq!(scene.files(), 1);
}
