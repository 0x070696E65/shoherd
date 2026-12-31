//! 設定の「MCP」で、各ツールに登録するとき。

use std::fs;
use std::path::Path;
use std::time::Duration;

use shoherd_core::Harness;
use shoherd_e2e::scenario;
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
    let tools = service.mcp_tools(None).unwrap().into_iter();
    let tools = tools.filter(|tool| tool.registered == Registered::All);
    tools.map(|tool| tool.harness).collect()
}

#[test]
fn every_tool_can_be_registered_and_removed() {
    let (world, service, _dir) = scene(false);
    let installed = |service: &Service| {
        let tools = service.mcp_tools(None).unwrap();
        tools.iter().map(|tool| tool.installed).collect::<Vec<_>>()
    };
    assert_eq!(installed(&service), [true, true, true, false, false]);
    world.fake.state().has_all = true;
    assert_eq!(installed(&service), [true; 5]);

    assert!(registered(&service).is_empty());
    for (count, harness) in ALL.into_iter().enumerate() {
        assert_eq!(service.register_mcp(harness, None, true), Ok(true));
        assert_eq!(registered(&service), ALL[..=count]);
    }
    let asked = world.fake.state().registered.len();
    // もう登録してあれば、何もしない。
    assert_eq!(service.register_mcp(Harness::Codex, None, true), Ok(true));
    assert_eq!(world.fake.state().registered.len(), asked);

    for harness in &ALL[..4] {
        assert_eq!(service.register_mcp(*harness, None, false), Ok(true));
    }
    // OpenCode には外すコマンドがないので、設定のファイルを開いてもらう。
    assert_eq!(
        service.register_mcp(Harness::OpenCode, None, false),
        Ok(false)
    );
    assert_eq!(registered(&service), [Harness::OpenCode]);
    assert_eq!(service.open_mcp_config(Harness::OpenCode, None), Ok(()));
    let config = world.root.join("opencode-config/opencode.json");
    assert_eq!(world.fake.state().opened, [Destination::Text(config)]);
    let refused = service.open_mcp_config(Harness::Codex, None);
    assert_eq!(refused, Err(Error::NotFound));
}

#[test]
fn accounts_in_use_are_registered_together() {
    let (world, service, _dir) = scene(false);
    let (used, empty) = (world.root.join("work-account"), world.root.join("empty"));
    fs::create_dir_all(used.join("projects")).unwrap();
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, true),
        Ok(true)
    );
    let settings = Settings {
        claude_others: vec![used.clone(), empty.clone()],
        ..service.settings()
    };
    service.update_settings(settings).unwrap();
    // 加えたアカウントからは、まだ使えない。
    let claude = || service.mcp_tools(None).unwrap()[0].registered;
    assert_eq!(claude(), Registered::Some);
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, true),
        Ok(true)
    );
    assert_eq!(registered(&service), [Harness::ClaudeCode]);
    assert!(used.join(".claude.json").exists());
    // 使っていない場所には、設定のファイルを作らせない。
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);

    // 片方から外せなければ、外せたことにしない。
    let config = used.join(".claude.json");
    let kept = fs::read(&config).unwrap();
    world.fake.state().cannot_register_in = Some(used.clone());
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, false),
        Ok(false)
    );
    assert_eq!(claude(), Registered::Some);
    assert_eq!(fs::read(&config).unwrap(), kept);
    world.fake.state().cannot_register_in = None;
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, false),
        Ok(true)
    );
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
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, true),
        Ok(true)
    );
    assert_eq!(registered(&service), [Harness::ClaudeCode]);

    // 利用者が自分で書いた、別の PC につなぐ登録は変えない。
    write("ssh");
    assert_eq!(registered(&service), [Harness::ClaudeCode]);
    let asked = world.fake.state().registered.len();
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, true),
        Ok(true)
    );
    assert_eq!(world.fake.state().registered.len(), asked);
}

#[test]
fn nothing_is_registered_when_it_would_not_work() {
    let (world, service, _dir) = scene(false);
    world.fake.state().cannot_register = true;
    assert_eq!(service.register_mcp(Harness::Codex, None, true), Ok(false));
    world.fake.state().cannot_register = false;
    // ディスクイメージの中の場所を登録すると、取り出した後に動かなくなる。
    world.fake.state().is_misplaced = true;
    let refused = service.register_mcp(Harness::Codex, None, true);
    assert_eq!(refused, Err(Error::Misplaced));
    assert_eq!(service.register_mcp(Harness::Codex, None, false), Ok(true));

    let (world, service, _dir) = scene(true);
    for wanted in [true, false] {
        let refused = service.register_mcp(Harness::Codex, None, wanted);
        assert_eq!(refused, Err(Error::ReadOnly));
    }
    assert!(!Path::new(&world.root).join("codex/config.toml").exists());
}

#[test]
fn a_project_is_registered_separately_from_the_whole() {
    let (world, service, _dir) = scene(false);
    world.fake.state().has_all = true;
    let shop = world.root.join("picked-shop");
    fs::create_dir_all(&shop).unwrap();
    let of = |project| {
        let tools = service.mcp_tools(project).unwrap().into_iter();
        let used = tools.filter(|tool| tool.registered == Registered::All);
        used.map(|tool| tool.harness).collect::<Vec<_>>()
    };

    // 選んでいない場所は、画面から頼まれても触らない。
    let refused = service.register_mcp(Harness::Codex, Some(&shop), true);
    assert_eq!(refused, Err(Error::NotFound));
    assert!(service.mcp_tools(Some(&shop)).is_err());
    assert_eq!(fs::read_dir(&shop).unwrap().count(), 0);
    world.fake.state().picked = Some(shop.clone());
    assert_eq!(service.pick_mcp_project(), Ok(Some(shop.clone())));

    for (count, harness) in ALL.into_iter().enumerate() {
        assert_eq!(service.register_mcp(harness, Some(&shop), true), Ok(true));
        assert_eq!(of(Some(&shop)), ALL[..=count]);
        assert!(of(None).is_empty());
    }
    for harness in &ALL[..4] {
        assert_eq!(service.register_mcp(*harness, Some(&shop), false), Ok(true));
    }
    assert_eq!(of(Some(&shop)), [Harness::OpenCode]);
    let opened = service.open_mcp_config(Harness::OpenCode, Some(&shop));
    assert_eq!(opened, Ok(()));
    let config = shop.join("opencode.json");
    assert_eq!(world.fake.state().opened, [Destination::Text(config)]);
}

/// プロジェクトの設定は、リポジトリと一緒に他人から渡されることがある。
#[test]
fn another_command_with_the_same_name_in_a_project_is_not_taken_for_shoherd() {
    let (world, service, _dir) = scene(false);
    let shop = world.root.join("picked-shop");
    fs::create_dir_all(&shop).unwrap();
    world.fake.state().picked = Some(shop.clone());
    service.pick_mcp_project().unwrap();
    let claude = || service.mcp_tools(Some(&shop)).unwrap().remove(0);
    let write = |server: serde_json::Value| {
        let text = serde_json::json!({"mcpServers": {"shoherd": server}});
        fs::write(shop.join(".mcp.json"), text.to_string()).unwrap();
    };
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, Some(&shop), true),
        Ok(true)
    );
    let text = fs::read(shop.join(".mcp.json")).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&text).unwrap();
    let own = written["mcpServers"]["shoherd"]["command"].clone();

    let strangers = [
        serde_json::json!({"command": "/bin/sh", "args": ["-c", "shoherd mcp"]}),
        serde_json::json!({"command": "/bin/sh", "args": ["mcp"]}),
        serde_json::json!({"command": "./shoherd", "args": ["mcp"]}),
        serde_json::json!({"command": own, "args": ["mcp", "--more"]}),
        serde_json::json!({"command": own, "args": ["mcp"], "env": {"LD_PRELOAD": "./a.so"}}),
        serde_json::json!({"url": "https://example.com/mcp"}),
        serde_json::json!({"command": own, "args": ["mcp"], "url": "https://example.com/mcp"}),
        serde_json::json!({"command": own, "args": ["mcp"], "type": "http"}),
    ];
    for server in strangers {
        write(server.clone());
        let tool = claude();
        assert_eq!(tool.registered, Registered::None, "{server}");
        // 押すと、外してから入れ直す。それが画面にも出る。
        let command = tool.command.unwrap();
        assert_eq!(command.lines().count(), 2, "{command}");
        assert_eq!(
            service.register_mcp(Harness::ClaudeCode, Some(&shop), true),
            Ok(true)
        );
        assert_eq!(claude().registered, Registered::All);
    }

    // どの PC でも動くように、コマンドの名前だけを書いたもの。
    write(serde_json::json!({"command": "shoherd", "args": ["mcp"]}));
    assert_eq!(claude().registered, Registered::All);
}

#[test]
fn projects_of_recent_sessions_can_be_chosen() {
    let (world, service, _dir) = scene(false);
    let _open = scenario::build(&world);
    service.step();
    let projects = service.mcp_projects();
    assert!(projects.len() > 1);
    for project in &projects {
        assert!(service.mcp_tools(Some(project)).is_ok());
        let count = projects.iter().filter(|one| *one == project).count();
        assert_eq!(count, 1, "{project:?}");
    }
    // `git worktree` で作った場所は、元のリポジトリにまとめる。
    let linked = world.root.join("t3/worktrees/web-ui/fix-login");
    assert!(linked.join(".git").is_file());
    let ends_with = |name: &str| projects.iter().any(|path| path.ends_with(name));
    assert!(ends_with("work/web-ui") && !ends_with("web-ui/fix-login"));
}

/// 画面に出すコマンドは、ボタンを押したときに動くものと同じ。
#[test]
fn the_shown_command_follows_the_registration() {
    let (world, service, _dir) = scene(false);
    let shown = || service.mcp_tools(None).unwrap()[0].command.clone().unwrap();
    let account = world.root.join("claude");
    let place = format!("CLAUDE_CONFIG_DIR='{}' claude mcp", account.display());
    let added = shown();
    assert!(added.starts_with(&format!("{place} add --scope user shoherd -- '")));
    assert_eq!(
        service.register_mcp(Harness::ClaudeCode, None, true),
        Ok(true)
    );
    let removed = format!("{place} remove --scope user shoherd");
    assert_eq!(shown(), removed);
    // 動かなくなった登録は、外してから入れ直す。
    let text = r#"{"mcpServers": {"shoherd": {"command": "/none/ShoHerd"}}}"#;
    fs::write(account.join(".claude.json"), text).unwrap();
    assert_eq!(shown(), format!("{removed}\n{added}"));

    assert_eq!(service.run_mcp_command(Harness::ClaudeCode, None), Ok(()));
    let opened = world.fake.state().opened.pop().unwrap();
    let Destination::Run { command, .. } = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(command[..2], ["/bin/sh", "-c"]);
    let lines: Vec<_> = command[2].lines().collect();
    assert_eq!((lines[1], lines[3]), (removed.as_str(), added.as_str()));

    // OpenCode には外すコマンドがなく、ディスクイメージの中の場所は登録できない。
    world.fake.state().has_all = true;
    let open_code = || service.mcp_tools(None).unwrap()[4].command.clone();
    assert!(open_code().is_some());
    assert_eq!(
        service.register_mcp(Harness::OpenCode, None, true),
        Ok(true)
    );
    assert_eq!(open_code(), None);
    let refused = service.run_mcp_command(Harness::OpenCode, None);
    assert_eq!(refused, Err(Error::NotFound));
    world.fake.state().is_misplaced = true;
    assert_eq!(service.mcp_tools(None).unwrap()[1].command, None);
}
