//! 設定の「MCP」で、各ツールに登録するとき。

use std::fs;
use std::path::Path;
use std::time::Duration;

use shoherd_core::Harness;
use shoherd_e2e::world::World;
use shoherd_service::{Destination, Error, Registered, Service, Settings};

const ALL: [Harness; 5] = [
    Harness::ClaudeCode,
    Harness::Codex,
    Harness::Agy,
    Harness::Grok,
    Harness::OpenCode,
];

fn scene(read_only: bool) -> (World, Service, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = world.service("ja", Duration::from_millis(300), read_only);
    (world, service, dir)
}

fn registered(service: &Service) -> Vec<Harness> {
    let tools = service.mcp_tools().into_iter();
    let tools = tools.filter(|tool| tool.registered == Registered::All);
    tools.map(|tool| tool.harness).collect()
}

#[test]
fn every_tool_can_be_registered_and_removed() {
    let (world, service, _dir) = scene(false);
    let installed = |service: &Service| {
        let tools = service.mcp_tools();
        tools.iter().map(|tool| tool.installed).collect::<Vec<_>>()
    };
    assert_eq!(installed(&service), [true, true, true, false, false]);
    world.fake.state().has_all = true;
    assert_eq!(installed(&service), [true; 5]);

    assert!(registered(&service).is_empty());
    for (count, harness) in ALL.into_iter().enumerate() {
        assert_eq!(service.register_mcp(harness, true), Ok(true));
        assert_eq!(registered(&service), ALL[..=count]);
    }
    let asked = world.fake.state().registered.len();
    // もう登録してあれば、何もしない。
    assert_eq!(service.register_mcp(Harness::Codex, true), Ok(true));
    assert_eq!(world.fake.state().registered.len(), asked);

    for harness in &ALL[..4] {
        assert_eq!(service.register_mcp(*harness, false), Ok(true));
    }
    // OpenCode には外すコマンドがないので、設定のファイルを開いてもらう。
    assert_eq!(service.register_mcp(Harness::OpenCode, false), Ok(false));
    assert_eq!(registered(&service), [Harness::OpenCode]);
    assert_eq!(service.open_mcp_config(Harness::OpenCode), Ok(()));
    let config = world.root.join("opencode-config/opencode.json");
    assert_eq!(world.fake.state().opened, [Destination::Text(config)]);
    let refused = service.open_mcp_config(Harness::Codex);
    assert_eq!(refused, Err(Error::NotFound));
}

#[test]
fn accounts_in_use_are_registered_together() {
    let (world, service, _dir) = scene(false);
    let (used, empty) = (world.root.join("work-account"), world.root.join("empty"));
    fs::create_dir_all(used.join("projects")).unwrap();
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(service.register_mcp(Harness::ClaudeCode, true), Ok(true));
    let settings = Settings {
        claude_others: vec![used.clone(), empty.clone()],
        ..service.settings()
    };
    service.update_settings(settings).unwrap();
    // 加えたアカウントからは、まだ使えない。
    let claude = || service.mcp_tools()[0].registered;
    assert_eq!(claude(), Registered::Some);
    assert_eq!(service.register_mcp(Harness::ClaudeCode, true), Ok(true));
    assert_eq!(registered(&service), [Harness::ClaudeCode]);
    assert!(used.join(".claude.json").exists());
    // 使っていない場所には、設定のファイルを作らせない。
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);

    // 片方から外せなければ、外せたことにしない。
    let config = used.join(".claude.json");
    let kept = fs::read(&config).unwrap();
    world.fake.state().cannot_register_in = Some(used.clone());
    assert_eq!(service.register_mcp(Harness::ClaudeCode, false), Ok(false));
    assert_eq!(claude(), Registered::Some);
    assert_eq!(fs::read(&config).unwrap(), kept);
    world.fake.state().cannot_register_in = None;
    assert_eq!(service.register_mcp(Harness::ClaudeCode, false), Ok(true));
    assert_eq!(claude(), Registered::None);
}

#[test]
fn a_registration_that_no_longer_works_is_replaced() {
    let (world, service, _dir) = scene(false);
    let write = |command: &str| {
        let text = format!(r#"{{"mcpServers": {{"shoherd": {{"command": "{command}"}}}}}}"#);
        fs::write(world.root.join("claude/.claude.json"), text).unwrap();
    };
    // アプリを別の場所へ動かした。
    write("/none/ShoHerd.app/Contents/MacOS/shoherd-desktop");
    assert!(registered(&service).is_empty());
    assert_eq!(service.register_mcp(Harness::ClaudeCode, true), Ok(true));
    assert_eq!(registered(&service), [Harness::ClaudeCode]);

    // 利用者が自分で書いた、別の PC につなぐ登録は変えない。
    write("ssh");
    assert_eq!(registered(&service), [Harness::ClaudeCode]);
    let asked = world.fake.state().registered.len();
    assert_eq!(service.register_mcp(Harness::ClaudeCode, true), Ok(true));
    assert_eq!(world.fake.state().registered.len(), asked);
}

#[test]
fn nothing_is_registered_when_it_would_not_work() {
    let (world, service, _dir) = scene(false);
    world.fake.state().cannot_register = true;
    assert_eq!(service.register_mcp(Harness::Codex, true), Ok(false));
    world.fake.state().cannot_register = false;
    // ディスクイメージの中の場所を登録すると、取り出した後に動かなくなる。
    world.fake.state().is_misplaced = true;
    let refused = service.register_mcp(Harness::Codex, true);
    assert_eq!(refused, Err(Error::Misplaced));
    assert_eq!(service.register_mcp(Harness::Codex, false), Ok(true));

    let (world, service, _dir) = scene(true);
    for wanted in [true, false] {
        let refused = service.register_mcp(Harness::Codex, wanted);
        assert_eq!(refused, Err(Error::ReadOnly));
    }
    assert!(!Path::new(&world.root).join("codex/config.toml").exists());
}
