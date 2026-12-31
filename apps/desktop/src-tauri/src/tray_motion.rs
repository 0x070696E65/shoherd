//! Linux のトレイのアイコンを動かす。
//!
//! アイコンのファイルを替え続けると、GNOME はそのたびに読み直して上のバーを並べ直し、GPU のない PC では
//! CPU を4割使う。そこで止まったアイコンはそのまま残し、絵の画素を D-Bus の知らせに入れて送る。
//! 同じ PC で、1割の重さで済む。
//!
//! この知らせを使うのは GNOME の拡張機能（Ubuntu には始めから入っている）で、ほかのデスクトップでは、
//! 止まったアイコンのままになることがある。

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use gtk::gio::{
    BusType, Cancellable, DBusConnection, Settings, SettingsSchemaSource, bus_get_sync,
};
use gtk::glib::{ControlFlow, SourceId, Variant, monotonic_time, timeout_add_local};
use gtk::prelude::{SettingsExt, ToVariant};
use shoherd_core::{IconArt, Load, line_alpha};
use tauri::image::Image;
use tauri::tray::TrayIcon;

use crate::motion::{Pace, Show, turns};
use crate::wave::{LINE_WIDTH, SIDE, Wave};

/// トレイの ID。`PATH` の終わりにも入る。
pub const ID: &str = "shoherd";
/// libayatana-appindicator が、この項目を置く場所
const PATH: &str = "/org/ayatana/NotificationItem/tray_icon_tray_app_shoherd";
const ITEM: &str = "org.kde.StatusNotifierItem";
/// 動きを減らすとオフになる設定
const ANIMATIONS: &str = "enable-animations";
/// 1辺の画素数
const PIXELS: u16 = 44;
/// スリープの後などに、1回で大きく進めない
const LONGEST_STEP: f64 = 0.1;

enum Art {
    Wave(Wave),
    Design(IconArt),
}

struct Motion {
    icon: TrayIcon,
    bus: DBusConnection,
    /// デスクトップの設定。GNOME でなければ無い。
    desktop: Option<Settings>,
    show: Show,
    art: Art,
    pace: Pace,
    drawn_at: f64,
    /// 動きが終わったら出す、止まった絵
    still: Image<'static>,
    /// 止める時刻
    ends_at: Option<f64>,
    timer: Option<SourceId>,
}

thread_local! {
    static MOTION: RefCell<Option<Motion>> = const { RefCell::new(None) };
}

/// メインスレッドで呼ぶ。`show` が `None` なら止めて、`still` を出す。
///
/// 動いている途中で呼ぶと、続きから滑らかに変わる。止めるときは、止まったアイコンと同じ姿勢に
/// なるまで待つ。決まりは `specs/TrayMotion.tla` に書く。
pub fn show(icon: &TrayIcon, still: Image<'static>, show: Option<Show>) {
    MOTION.with_borrow_mut(|slot| {
        let running = slot.take().map(Motion::hold);
        *slot = match (running, show) {
            (Some(motion), Some(show)) => Some(motion.change(still, show)),
            (Some(motion), None) => motion.end(still),
            (None, Some(show)) => Motion::start(icon, still, show),
            (None, None) => {
                put(icon, still);
                None
            }
        }
        .map(Motion::go);
    });
}

fn put(icon: &TrayIcon, still: Image<'static>) {
    let _ = icon.set_icon(Some(still));
}

fn now() -> f64 {
    monotonic_time() as f64 / 1e6
}

/// 1回りに12コマは描く。
fn interval(load: Load) -> Duration {
    Duration::from_millis(match load {
        Load::Calm | Load::Working | Load::Light | Load::Moderate => 66,
        Load::Heavy => 50,
        Load::Extreme => 33,
    })
}

/// 描けない設計図なら、波にする。
fn art(show: &Show) -> Art {
    let drawn = show.icon.as_deref().and_then(IconArt::new);
    drawn.map_or_else(|| Art::Wave(Wave::new()), Art::Design)
}

impl Motion {
    fn start(icon: &TrayIcon, still: Image<'static>, show: Show) -> Option<Self> {
        put(icon, still.clone());
        Some(Self {
            icon: icon.clone(),
            // トレイの項目と同じ接続になる。
            bus: bus_get_sync(BusType::Session, None::<&Cancellable>).ok()?,
            desktop: desktop(),
            art: art(&show),
            pace: Pace::default().changed(now(), turns(show.load)),
            drawn_at: now(),
            show,
            still,
            ends_at: None,
            timer: None,
        })
    }

    fn change(mut self, still: Image<'static>, show: Show) -> Self {
        if self.show.icon != show.icon {
            self.art = art(&show);
            put(&self.icon, still.clone());
        }
        self.pace = self.pace.changed(now(), turns(show.load));
        (self.show, self.still, self.ends_at) = (show, still, None);
        self
    }

    fn end(mut self, still: Image<'static>) -> Option<Self> {
        self.still = still;
        let rest = match self.art {
            Art::Design(_) => self.pace.until_still(now()),
            Art::Wave(_) => None,
        };
        let Some(rest) = rest else {
            put(&self.icon, self.still);
            return None;
        };
        let ends_at = now() + rest.as_secs_f64();
        self.ends_at = self.ends_at.or(Some(ends_at));
        Some(self)
    }

    /// 前のタイマーを止める。残すと、また動かした後の絵を止めてしまう。
    fn hold(mut self) -> Self {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self
    }

    fn go(mut self) -> Self {
        self.timer = Some(timeout_add_local(interval(self.show.load), tick));
        self
    }

    /// 動きを減らす設定になっていないか。
    fn is_allowed(&self) -> bool {
        let desktop = self.desktop.as_ref();
        desktop.is_none_or(|settings| settings.boolean(ANIMATIONS))
    }

    fn draw(&mut self) {
        let elapsed = (now() - self.drawn_at).min(LONGEST_STEP);
        self.drawn_at = now();
        let alpha = match &mut self.art {
            Art::Design(art) => art.alpha(self.pace.phase_at(now()) as f32, PIXELS),
            Art::Wave(wave) => {
                wave.advance(self.show.load, elapsed);
                let points = wave.points().into_iter();
                let points: Vec<_> = points.map(|(x, y)| (x as f32, y as f32)).collect();
                line_alpha(&points, LINE_WIDTH as f32, SIDE as f32, PIXELS)
            }
        };
        let _ = self.bus.emit_signal(
            None,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            Some(&news(&alpha, crate::linux::bar_color())),
        );
    }
}

fn tick() -> ControlFlow {
    MOTION.with_borrow_mut(|slot| {
        let Some(motion) = slot else {
            return ControlFlow::Break;
        };
        if motion.ends_at.is_some_and(|at| at <= now()) {
            put(&motion.icon, motion.still.clone());
            *slot = None;
            return ControlFlow::Break;
        }
        if motion.is_allowed() {
            motion.draw();
        }
        ControlFlow::Continue
    })
}

/// X11 で動くと、GTK の設定には、動きを減らす設定が届かない。デスクトップの設定を直接読む。
/// 無い設定を開くとアプリが落ちるので、先に確かめる。
fn desktop() -> Option<Settings> {
    const INTERFACE: &str = "org.gnome.desktop.interface";
    let schema = SettingsSchemaSource::default()?.lookup(INTERFACE, true)?;
    let is_known = schema.has_key(ANIMATIONS);
    is_known.then(|| Settings::new(INTERFACE))
}

/// アイコンが変わったという知らせ。名前を空にすると、画素のほうが使われる。
fn news(alpha: &[u8], [red, green, blue]: [u8; 3]) -> Variant {
    let pixels: Vec<_> = (alpha.iter())
        .flat_map(|alpha| [*alpha, red, green, blue])
        .collect();
    let side = i32::from(PIXELS).to_variant();
    let pixels = Variant::array_from_fixed_array(&pixels);
    let image = Variant::tuple_from_iter([side.clone(), side, pixels]);
    let changed = HashMap::from([
        ("IconName", "".to_variant()),
        (
            "IconPixmap",
            Variant::array_from_iter::<(i32, i32, Vec<u8>)>([image]),
        ),
    ]);
    (ITEM, changed, Vec::<String>::new()).to_variant()
}

#[cfg(test)]
mod tests {
    use gtk::glib::VariantDict;

    use super::*;

    #[test]
    fn the_news_has_the_shape_the_desktop_reads() {
        let news = news(&[7; 44 * 44], [1, 2, 3]);
        assert_eq!(news.type_().as_str(), "(sa{sv}as)");
        let changed = VariantDict::new(Some(&news.child_value(1)));
        let find = |name: &str| changed.lookup_value(name, None).unwrap();
        assert_eq!(find("IconName").str(), Some(""));
        let images = find("IconPixmap");
        assert_eq!(images.type_().as_str(), "a(iiay)");
        let (width, height, pixels) = images.child_value(0).get::<(i32, i32, Vec<u8>)>().unwrap();
        assert_eq!((width, height, pixels.len()), (44, 44, 44 * 44 * 4));
        assert_eq!(pixels[..4], [7, 1, 2, 3]);
    }

    #[test]
    fn one_turn_has_enough_frames() {
        for load in [
            Load::Working,
            Load::Light,
            Load::Moderate,
            Load::Heavy,
            Load::Extreme,
        ] {
            assert!(
                1.0 / turns(load) / interval(load).as_secs_f64() >= 12.0,
                "{load:?}"
            );
        }
    }
}
