//! 新しい版を調べ、頼まれたときだけ入れ替える。決まりは specs/Update.tla。

use std::sync::Arc;
use std::time::Duration;

use shoherd_e2e::world::World;
use shoherd_service::{Error, Service, Settings, Tray};

struct Scene {
    world: World,
    service: Arc<Service>,
    _dir: tempfile::TempDir,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = start(&world);
    Scene {
        world,
        service,
        _dir: dir,
    }
}

fn start(world: &World) -> Arc<Service> {
    Arc::new(world.service("ja", Duration::from_millis(300), false))
}

impl Scene {
    fn release(&self, version: &str) {
        self.world.fake.state().updates.server = Some(version.into());
    }

    fn offer(&self) -> Option<String> {
        self.service.update().offer
    }

    fn installed(&self) -> Vec<String> {
        self.world.fake.state().updates.installed.clone()
    }

    fn restarts(&self) -> usize {
        self.world.fake.state().updates.restarts
    }

    fn tray(&self) -> Tray {
        self.world.fake.state().tray.clone().unwrap()
    }
}

#[test]
fn a_new_version_waits_for_the_user() {
    let scene = scene();
    assert!(scene.service.is_update_check_due());
    let view = scene.service.check_update().unwrap();
    assert_eq!((view.version.as_str(), view.offer), ("0.1.0", None));
    assert!(view.checked_at.is_some());
    assert!(!scene.service.is_update_check_due());

    scene.release("0.2.0");
    let view = scene.service.check_update().unwrap();
    assert_eq!(view.offer.as_deref(), Some("0.2.0"));
    assert_eq!(scene.tray().update.unwrap().text, "0.2.0 に更新して再起動");
    // 見つけただけでは、入れ替えない。
    assert!(scene.installed().is_empty());

    scene.service.install_update().unwrap();
    assert_eq!(scene.installed(), ["0.2.0"]);
    assert_eq!(scene.restarts(), 1);
}

#[test]
fn nothing_is_asked_while_the_setting_is_off() {
    let scene = scene();
    let settings = Settings {
        check_updates: false,
        ..scene.service.settings()
    };
    scene.service.update_settings(settings).unwrap();
    assert!(!scene.service.is_update_check_due());
    // 頼まれたときは、オフのままでも調べる。
    scene.release("0.2.0");
    scene.service.check_update().unwrap();
    assert_eq!(scene.offer().as_deref(), Some("0.2.0"));
}

#[test]
fn a_failed_check_keeps_the_last_answer() {
    let scene = scene();
    scene.release("0.2.0");
    let checked_at = scene.service.check_update().unwrap().checked_at;
    scene.world.fake.state().updates.is_offline = true;
    let error = scene.service.check_update().unwrap_err();
    assert_eq!(error, Error::Failed("offline".into()));
    let view = scene.service.update();
    assert_eq!(view.offer.as_deref(), Some("0.2.0"));
    assert_eq!(view.checked_at, checked_at);
}

#[test]
fn an_answer_that_arrives_later_does_not_change_what_is_installed() {
    let scene = scene();
    scene.release("0.2.0");
    scene.service.check_update().unwrap();

    scene.release("0.3.0");
    let service = Arc::clone(&scene.service);
    scene.world.fake.state().updates.during_install = Some(Box::new(move || {
        let view = service.check_update().unwrap();
        assert_eq!(view.offer.as_deref(), Some("0.2.0"));
        assert_eq!(view.progress, Some(42));
    }));
    scene.service.install_update().unwrap();
    assert_eq!(scene.installed(), ["0.2.0"]);
}

#[test]
fn an_update_can_be_asked_during_a_check() {
    let scene = scene();
    scene.release("0.2.0");
    scene.service.check_update().unwrap();
    let service = Arc::clone(&scene.service);
    scene.world.fake.state().updates.during_check =
        Some(Box::new(move || service.install_update().unwrap()));
    scene.service.check_update().unwrap();
    assert_eq!(scene.installed(), ["0.2.0"]);
}

#[test]
fn asking_twice_installs_once() {
    let scene = scene();
    scene.release("0.2.0");
    scene.service.check_update().unwrap();
    let service = Arc::clone(&scene.service);
    let fake = scene.world.fake.clone();
    scene.world.fake.state().updates.during_install = Some(Box::new(move || {
        let shown = fake.state().tray.clone().unwrap().update.unwrap();
        assert!(shown.is_busy);
        service.install_update().unwrap();
    }));
    scene.service.install_update().unwrap();
    assert_eq!(scene.installed().len(), 1);
    assert_eq!(scene.restarts(), 1);
}

#[test]
fn a_failed_install_can_be_asked_again() {
    let scene = scene();
    let error = scene.service.install_update().unwrap_err();
    assert_eq!(error, Error::NotFound);

    scene.release("0.2.0");
    scene.service.check_update().unwrap();
    scene.world.fake.state().updates.cannot_install = true;
    let error = scene.service.install_update().unwrap_err();
    assert_eq!(error, Error::Failed("broken".into()));
    let view = scene.service.update();
    assert_eq!(
        (view.offer.as_deref(), view.progress),
        (Some("0.2.0"), None)
    );
    assert!(!scene.tray().update.unwrap().is_busy);
    assert_eq!(scene.restarts(), 0);

    scene.world.fake.state().updates.cannot_install = false;
    scene.service.install_update().unwrap();
    assert_eq!(scene.restarts(), 1);
}

#[test]
fn the_new_version_is_told_once_after_the_restart() {
    let scene = scene();
    assert_eq!(scene.service.take_updated(), None);
    scene.release("0.2.0");
    scene.service.check_update().unwrap();
    scene.service.install_update().unwrap();

    let next = start(&scene.world);
    assert_eq!(next.take_updated().as_deref(), Some("0.2.0"));
    assert_eq!(next.take_updated(), None);
    assert_eq!(start(&scene.world).take_updated(), None);
}

#[test]
fn a_read_only_app_is_not_replaced() {
    let scene = scene();
    scene.release("0.2.0");
    let service = scene.world.service("ja", Duration::ZERO, true);
    service.check_update().unwrap();
    assert_eq!(service.install_update().unwrap_err(), Error::ReadOnly);
    assert!(scene.installed().is_empty());
}
