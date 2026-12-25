//! 画面の位置と大きさを、つないでいるディスプレイの組み合わせごとに覚える。
//!
//! 保存するのは利用者が決めたものだけで、抜き差しのときに OS が動かした位置は保存しない。
//! 決まりは `specs/Placement.tla` に書く。

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use capataz_service::write_json;
use serde::{Deserialize, Serialize};

/// 抜き差しに伴う OS の処理が、済んだとみなすまでの時間。
pub const SETTLE: Duration = Duration::from_secs(1);
/// 覚えておく組み合わせの数。
const MAX_PLACES: usize = 10;

/// 左上の位置と大きさ。画面の倍率によらない単位で表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    /// `window` の上の端の中央が入っているか。
    fn has_top_of(self, window: Self) -> bool {
        let x = window.x.saturating_add(window.width / 2);
        (self.x..self.x + self.width).contains(&x)
            && (self.y..self.y + self.height).contains(&window.y)
    }

    /// `window` と同じ大きさで中央に置く。入らなければ縮める。
    fn center(self, window: Self) -> Self {
        let width = window.width.min(self.width);
        let height = window.height.min(self.height);
        Self {
            x: self.x + (self.width - width) / 2,
            y: self.y + (self.height - height) / 2,
            width,
            height,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// つないでいるディスプレイ。並び順は揃えてある
    pub displays: Vec<Area>,
    pub window: Area,
    /// macOS では、大きさから決まるので使わない
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Default)]
pub struct Placement {
    /// 保存先。読み取り専用なら `None`
    path: Option<PathBuf>,
    /// 組み合わせごとに1つ。新しく使ったものが先
    places: Vec<Place>,
    /// 最後に落ち着いていた位置。これと違えば、利用者が動かしたとみなす
    base: Option<Place>,
    /// 前に見た位置と、そこに来たのを見つけた時刻
    seen: Option<(Place, Instant)>,
    /// ディスプレイが変わった時刻。`base` を取り直すまで残す
    changed: Option<Instant>,
}

impl Placement {
    /// 読めなければ、何も覚えていないものとして始める。
    pub fn load(path: PathBuf, read_only: bool) -> Self {
        let bytes = fs::read(&path).unwrap_or_default();
        Self {
            places: serde_json::from_slice(&bytes).unwrap_or_default(),
            path: (!read_only).then_some(path),
            ..Self::default()
        }
    }

    /// 開く位置。初めての組み合わせなら、直前の大きさで `main` の中央にする。何も覚えていなければ `None`。
    pub fn opens_at(&mut self, displays: &[Area], main: Option<Area>) -> Option<Place> {
        let is_usable = |place: &Place| {
            place.displays == displays && displays.iter().any(|area| area.has_top_of(place.window))
        };
        if let Some(index) = self.places.iter().position(is_usable) {
            if index > 0 {
                self.places[..=index].rotate_right(1);
                self.write();
            }
            return self.places.first().cloned();
        }
        let last = self.places.first()?;
        Some(Place {
            displays: displays.to_vec(),
            window: main?.center(last.window),
            maximized: last.maximized,
        })
    }

    /// 最後に落ち着いていた位置が `place` か。
    pub fn is_at(&self, place: &Place) -> bool {
        self.base.as_ref() == Some(place)
    }

    /// ここからの違いを、利用者が動かしたものとみなす。
    pub fn start_from(&mut self, place: Option<Place>) {
        self.base = place;
        self.seen = None;
        self.changed = None;
    }

    /// ディスプレイが変わった。OS が動かし終えるまで、`base` を決めない。
    pub fn displays_changed(&mut self, now: Instant) {
        self.start_from(None);
        self.changed = Some(now);
    }

    /// 最後にディスプレイが変わってから `SETTLE` たったか。
    pub fn is_due(&self, now: Instant) -> bool {
        self.changed.is_some_and(|at| now >= at + SETTLE)
    }

    /// 監視のたびに呼ぶ。動かしている途中の位置は使わない。
    pub fn observe(&mut self, place: Place, now: Instant) {
        match &self.seen {
            Some((seen, since)) if *seen == place => {
                if now >= *since + SETTLE {
                    self.accept(place);
                }
            }
            _ => self.seen = Some((place, now)),
        }
    }

    /// `place` に落ち着いたとみなす。利用者が動かしていたら保存する。
    pub fn accept(&mut self, place: Place) {
        let is_moved = |base: &Place| base.displays == place.displays && *base != place;
        if self.base.as_ref().is_some_and(is_moved) {
            self.places.retain(|it| it.displays != place.displays);
            self.places.insert(0, place.clone());
            self.places.truncate(MAX_PLACES);
            self.write();
        }
        self.base = Some(place);
    }

    fn write(&self) {
        let Some(path) = &self.path else { return };
        if let Err(error) = write_json(path, &self.places) {
            eprintln!("画面の位置を保存できませんでした: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    const BUILT_IN: Area = area(0, 0, 1512, 982);
    const EXTERNAL: Area = area(-2048, -170, 2048, 1152);
    const BOTH: [Area; 2] = [EXTERNAL, BUILT_IN];

    fn place(displays: &[Area], window: Area) -> Place {
        Place {
            displays: displays.to_vec(),
            window,
            maximized: false,
        }
    }

    /// 監視で2回見て、落ち着いたことにする。
    fn settle(placement: &mut Placement, place: &Place, now: &mut Instant) {
        for _ in 0..2 {
            placement.observe(place.clone(), *now);
            *now += SETTLE * 2;
        }
    }

    #[test]
    fn a_window_opens_where_the_user_left_it_for_the_same_displays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let mut now = Instant::now();
        let mut first = Placement::load(path.clone(), false);
        assert_eq!(first.opens_at(&BOTH, Some(BUILT_IN)), None);
        let large = place(&BOTH, area(-1900, -100, 1700, 1000));
        let small = place(&[BUILT_IN], area(40, 60, 900, 700));
        first.start_from(Some(place(&BOTH, area(200, 100, 1100, 760))));
        settle(&mut first, &large, &mut now);
        first.start_from(Some(place(&[BUILT_IN], area(0, 0, 1512, 900))));
        // 閉じるか終了するときは、落ち着くのを待たない。
        first.accept(small.clone());

        let mut next = Placement::load(path.clone(), false);
        assert_eq!(next.opens_at(&BOTH, Some(BUILT_IN)), Some(large.clone()));
        assert_eq!(next.opens_at(&[BUILT_IN], Some(BUILT_IN)), Some(small));
        // 大きさは、最後に使ったものを引き継ぐ。
        assert_eq!(next.opens_at(&BOTH, Some(BUILT_IN)), Some(large));
        let other = area(0, 0, 1920, 1050);
        let opened = Placement::load(path, true).opens_at(&[other], Some(other));
        assert_eq!(opened, Some(place(&[other], area(110, 25, 1700, 1000))));
    }

    #[test]
    fn a_window_too_large_for_new_displays_shrinks_to_fit() {
        let work = area(0, 38, 1512, 944);
        assert_eq!(work.center(area(-1900, -100, 1700, 1000)), work);
        assert_eq!(
            work.center(area(0, 0, 1100, 760)),
            area(206, 130, 1100, 760)
        );
    }

    #[test]
    fn a_place_the_system_chose_is_not_remembered() {
        let mut now = Instant::now();
        let mut placement = Placement::default();
        let start = place(&BOTH, area(-1900, -100, 1100, 760));
        let shoved = area(0, 38, 1100, 760);
        placement.start_from(Some(start.clone()));
        // ディスプレイの一覧が変わるのと、OS が動かすのは、どちらが先に見えることもある。
        for displays in [&BOTH[..], &[BUILT_IN]] {
            placement.observe(place(displays, shoved), now);
            now += SETTLE / 4;
        }
        settle(&mut placement, &place(&[BUILT_IN], shoved), &mut now);
        assert_eq!(placement.places, []);

        // すぐにつなぎ直すと、組み合わせは同じまま、位置だけが違って見える。
        placement.start_from(Some(start));
        placement.displays_changed(now);
        assert!(!placement.is_due(now + SETTLE / 2));
        assert!(placement.is_due(now + SETTLE));
        settle(&mut placement, &place(&BOTH, shoved), &mut now);
        assert_eq!(placement.places, []);

        // その後に利用者が動かせば、保存する。
        let chosen = place(&BOTH, area(100, 100, 1100, 760));
        settle(&mut placement, &chosen, &mut now);
        assert_eq!(placement.places, [chosen]);
    }

    #[test]
    fn a_window_being_dragged_is_not_saved_until_it_stops() {
        let mut now = Instant::now();
        let mut placement = Placement::default();
        placement.start_from(Some(place(&[BUILT_IN], area(0, 38, 1100, 760))));
        for x in 1..5 {
            placement.observe(place(&[BUILT_IN], area(x, 38, 1100, 760)), now);
            now += SETTLE * 2;
        }
        // 続けて監視が起きても、時間がたつまでは待つ。
        placement.observe(place(&[BUILT_IN], area(9, 38, 1100, 760)), now);
        placement.observe(place(&[BUILT_IN], area(9, 38, 1100, 760)), now);
        assert_eq!(placement.places, []);
    }

    #[test]
    fn a_place_out_of_reach_and_a_broken_file_are_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let hidden = place(&[BUILT_IN], area(1400, 100, 1100, 760));
        write_json(&path, &[hidden]).unwrap();
        let opened = Placement::load(path.clone(), true).opens_at(&[BUILT_IN], Some(BUILT_IN));
        assert_eq!(opened.unwrap().window, area(206, 111, 1100, 760));
        fs::write(&path, "{").unwrap();
        let opened = Placement::load(path, true).opens_at(&[BUILT_IN], Some(BUILT_IN));
        assert_eq!(opened, None);
    }

    #[test]
    fn a_read_only_app_keeps_places_without_writing_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("window.json");
        let mut placement = Placement::load(path.clone(), true);
        let chosen = place(&[BUILT_IN], area(10, 50, 1000, 700));
        placement.start_from(Some(place(&[BUILT_IN], area(0, 38, 1100, 760))));
        placement.accept(chosen.clone());
        assert_eq!(placement.opens_at(&[BUILT_IN], None), Some(chosen));
        assert!(!path.exists());
    }
}
