//! セッションの、外との通信を見て、書き出す。

use std::fs;
use std::time::{Duration, Instant};

use shoherd_core::{Action, ActionKind};
use shoherd_e2e::scenario;
use shoherd_e2e::world::World;
use shoherd_service::{NetworkView, Service};

const ID: &str = "claude-code:net";

struct Scene {
    world: World,
    service: Service,
    _dir: tempfile::TempDir,
}

fn scene(read_only: bool) -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = world.service("ja", Duration::from_millis(300), read_only);
    service.step();
    scenario::traffic(&world);
    service.step();
    Scene {
        world,
        service,
        _dir: dir,
    }
}

impl Scene {
    fn view(&self) -> NetworkView {
        self.service.network(ID, None, None, 100).unwrap().unwrap()
    }

    /// 相手の名前は裏で聞くので、分かるまで待つ。
    fn settled(&self) -> NetworkView {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            self.service.step();
            let view = self.view();
            let is_known = view.rows.iter().any(|row| {
                let is_mcp = matches!(row.exchange.action, Action::Mcp { .. });
                is_mcp && row.exchange.measured.is_some()
            });
            if is_known {
                return view;
            }
            assert!(Instant::now() < limit, "相手の名前が分からない");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn amounts(view: &NetworkView) -> Vec<Option<(u64, u64)>> {
    let rows = view.rows.iter().map(|row| &row.exchange.measured);
    rows.map(|measured| measured.as_ref().map(|one| (one.sent, one.received)))
        .collect()
}

#[test]
fn the_record_survives_a_restart_and_shows_where_measuring_stopped() {
    let scene = scene(false);
    let before = scene.settled();
    assert_eq!(
        (before.total, before.sent, before.received),
        (9, 272_000, 96_566)
    );
    scene.service.stop_traffic();
    assert!(!scene.world.fake.state().is_measuring);

    // 起動し直しても、測った量と名前は残っている。
    let next = scene.world.service("ja", Duration::from_millis(300), false);
    next.step();
    let after = next.network(ID, None, None, 100).unwrap().unwrap();
    assert_eq!(amounts(&after), amounts(&before));
    let marks = after.rows.iter().filter(|row| row.measured_from.is_some());
    assert_eq!(marks.count(), 1);
}

#[test]
fn nothing_is_sent_again_until_something_changes() {
    let scene = scene(false);
    let view = scene.settled();
    let seen = Some(view.mark.as_str());
    assert_eq!(scene.service.network(ID, seen, None, 100).unwrap(), None);
    scenario::request(&scene.world);
    scene.service.step();
    let next = scene.service.network(ID, seen, None, 100).unwrap().unwrap();
    assert_eq!(next.total, view.total + 1);

    let kind = Some(ActionKind::Model);
    let models = scene.service.network(ID, None, kind, 2).unwrap().unwrap();
    assert_eq!((models.rows.len(), models.total), (2, 4));
    assert_eq!(models.counts, next.counts);
}

#[test]
fn every_round_trip_is_written_to_the_chosen_file() {
    let scene = scene(false);
    scene.settled();
    // 保存先を選ばなければ、何も作らない。
    assert!(!scene.service.export_network(ID).unwrap());
    let folder = scene.world.root.join("work/net");
    scene.world.fake.state().picked = Some(folder.clone());
    assert!(scene.service.export_network(ID).unwrap());
    let files = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path());
    let mut logs = files.filter(|path| path.extension().is_some_and(|kind| kind == "log"));
    let text = fs::read_to_string(logs.next().unwrap()).unwrap();
    let rows: Vec<_> = text.lines().filter(|line| !line.starts_with('#')).collect();
    assert_eq!(rows.len(), 9);
    // 古い順に並ぶ。
    assert!(
        rows[0].contains("sent=- received=- duration=10.0s"),
        "{}",
        rows[0]
    );
    assert!(rows[8].contains("state=running"), "{}", rows[8]);
    assert!(
        rows[6].contains(r#"command="git push origin main""#),
        "{}",
        rows[6]
    );
    assert!(!text.contains("abc123"));
}

#[test]
fn nothing_is_measured_while_paused_or_only_looking() {
    let looking = scene(true);
    assert!(!looking.world.fake.state().is_measuring);
    assert!(amounts(&looking.view()).iter().all(Option::is_none));

    let scene = scene(false);
    let mut settings = scene.service.settings();
    settings.monitoring = false;
    scene.service.update_settings(settings).unwrap();
    scene.service.step();
    assert!(!scene.world.fake.state().is_measuring);
}
