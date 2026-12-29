//! セッションで作ったファイルを見て、開く。

use std::fs;
use std::path::Path;
use std::time::Duration;

use shoherd_e2e::scenario;
use shoherd_e2e::world::World;
use shoherd_service::{Destination, OpenWith};

const ID: &str = "claude-code:made";

#[test]
fn made_files_are_listed_and_only_they_can_be_opened() {
    let dir = tempfile::tempdir().unwrap();
    let world = World::new(dir.path()).unwrap();
    let service = world.service("ja", Duration::from_millis(300), true);
    scenario::made(&world);
    service.step();

    let repo = dir.path().canonicalize().unwrap().join("work/made");
    let path = |name: &str| repo.join(name).display().to_string();
    let names = || {
        let view = service.session_files(ID, None).unwrap().unwrap();
        let names = view.list.parts.into_iter().map(|part| part.name);
        (names.collect::<Vec<_>>(), view.mark)
    };
    assert_eq!(names().0, [path("dist/"), path("plan.md")]);

    let inside = service.session_folder(ID, &repo.join("dist/")).unwrap();
    let inside: Vec<_> = inside.parts.iter().map(|part| part.name.as_str()).collect();
    assert_eq!(inside, ["images/", "index.html"]);
    let deeper = repo.join("dist/images/");
    assert_eq!(service.session_folder(ID, &deeper).unwrap().count, 2);

    let open = |path: &Path| service.open_session_file(ID, path, OpenWith::Files);
    open(&repo.join("dist/index.html")).unwrap();
    let opened = world.fake.state().opened.last().cloned();
    let page = repo.join("dist/index.html");
    assert_eq!(opened, Some(Destination::Reveal(page)));
    // 一覧にない場所は、画面から頼まれても開かない。
    for outside in ["package.json", "", "dist/../package.json", "../made-other"] {
        assert!(open(&repo.join(outside)).is_err(), "{outside}");
        assert!(service.session_folder(ID, &repo.join(outside)).is_err());
    }

    // 会話が進まなくても、更新を頼まれれば調べ直す。
    fs::remove_file(repo.join("plan.md")).unwrap();
    assert_eq!(names().0, [path("dist/")]);
    // 記録が変わるまでは、調べ直さない。
    let (_, mark) = names();
    assert_eq!(service.session_files(ID, Some(&mark)).unwrap(), None);
}
