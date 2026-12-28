//! ログイン時の自動起動を、始めからオンにする。決まりは specs/Autostart.tla。

use std::time::Duration;

use serde_json::{from_value, json};
use shoherd_e2e::world::World;
use shoherd_service::Service;

struct Scene {
    world: World,
    _dir: tempfile::TempDir,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    Scene { world, _dir: dir }
}

impl Scene {
    fn launch(&self) -> Service {
        self.open(false)
    }

    fn open(&self, read_only: bool) -> Service {
        let service = (self.world).service("ja", Duration::from_millis(300), read_only);
        service.enable_autostart_once();
        service
    }

    fn is_on(&self) -> bool {
        self.world.fake.state().autostart
    }
}

fn choose(service: &Service, enabled: bool) {
    let request = json!({"type": "set-autostart", "enabled": enabled});
    service.handle(from_value(request).unwrap()).unwrap();
}

#[test]
fn it_is_on_from_the_start_until_the_user_turns_it_off() {
    let scene = scene();
    let service = scene.launch();
    assert!(scene.is_on());
    choose(&service, false);
    scene.launch();
    assert!(!scene.is_on());
}

#[test]
fn only_an_app_in_its_place_is_registered() {
    let scene = scene();
    scene.world.fake.state().is_misplaced = true;
    scene.launch();
    assert!(!scene.is_on());
    scene.world.fake.state().is_misplaced = false;
    scene.launch();
    assert!(scene.is_on());
}

#[test]
fn a_choice_made_before_moving_the_app_is_kept() {
    let scene = scene();
    scene.world.fake.state().is_misplaced = true;
    choose(&scene.launch(), false);
    scene.world.fake.state().is_misplaced = false;
    scene.launch();
    assert!(!scene.is_on());
}

#[test]
fn a_failure_is_tried_again_at_the_next_launch() {
    let scene = scene();
    scene.world.fake.state().cannot_autostart = true;
    scene.launch();
    scene.world.fake.state().cannot_autostart = false;
    scene.launch();
    assert!(scene.is_on());
}

#[test]
fn nothing_is_registered_when_read_only() {
    let scene = scene();
    scene.open(true);
    assert!(!scene.is_on());
}
