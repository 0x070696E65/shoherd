//! アプリのロゴを、zip にまとめて保存する。

use std::fs;
use std::io::{Cursor, Write};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Deserialize;
use shoherd_core::Millis;
use zip::write::SimpleFileOptions;
use zip::{DateTime, ZipWriter};

use crate::service::{Error, Service};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Logo {
    Icon,
    /// アイコンから背景を除いた羊
    Foreground,
    /// 羊と名前を横に並べたもの
    Name,
}

macro_rules! file {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../apps/desktop/logos/", $name)),
        )
    };
}

impl Logo {
    fn files(self) -> &'static [(&'static str, &'static [u8])] {
        match self {
            Self::Icon => &[file!("shoherd-icon.svg"), file!("shoherd-icon.png")],
            Self::Foreground => &[
                file!("shoherd-foreground.svg"),
                file!("shoherd-foreground.png"),
            ],
            // 背景が暗い所と明るい所のどちらにも置けるようにする。
            Self::Name => &[
                file!("shoherd-logo-white.svg"),
                file!("shoherd-logo-white.png"),
                file!("shoherd-logo-black.svg"),
                file!("shoherd-logo-black.png"),
            ],
        }
    }
}

impl Service {
    /// 選んだ場所に保存する。取り消したら `false`
    pub fn save_logos(&self, logos: &[Logo]) -> Result<bool, Error> {
        let Some(path) = self.ports.desktop.pick_save("shoherd-logos.zip")? else {
            return Ok(false);
        };
        let archive = archive(logos, (self.ports.now)());
        fs::write(
            path,
            archive.map_err(|error| Error::Failed(error.to_string()))?,
        )?;
        Ok(true)
    }
}

fn archive(logos: &[Logo], now: Millis) -> zip::result::ZipResult<Vec<u8>> {
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(local(now).unwrap_or_default());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in logos.iter().flat_map(|logo| logo.files()) {
        zip.start_file(*name, options)?;
        zip.write_all(content)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// zip には、その土地の時刻を書く。
fn local(now: Millis) -> Option<DateTime> {
    let at = Timestamp::from_millisecond(now).ok()?;
    let at = at.to_zoned_datetime(TimeZone::system());
    let [month, day, hour, minute, second] =
        [at.month(), at.day(), at.hour(), at.minute(), at.second()].map(i8::unsigned_abs);
    let year = u16::try_from(at.year()).ok()?;
    DateTime::from_date_and_time(year, month, day, hour, minute, second).ok()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    const ALL: [Logo; 3] = [Logo::Icon, Logo::Foreground, Logo::Name];

    #[test]
    fn only_the_chosen_logos_are_packed() {
        let packed = |logos: &[Logo]| {
            let bytes = archive(logos, 1_800_000_000_000).unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
            (0..zip.len())
                .map(|index| {
                    let mut file = zip.by_index(index).unwrap();
                    let mut content = Vec::new();
                    file.read_to_end(&mut content).unwrap();
                    assert_eq!(file.last_modified().unwrap().year(), 2027);
                    (file.name().unwrap().into_owned(), content)
                })
                .collect::<Vec<_>>()
        };
        let one = packed(&[Logo::Foreground]);
        assert_eq!(one.len(), 2);
        assert_eq!(one[0].0, "shoherd-foreground.svg");
        assert_eq!(one[0].1, Logo::Foreground.files()[0].1);
        assert!(one[1].1.starts_with(b"\x89PNG"));
        assert_eq!(packed(&ALL).len(), 8);
    }

    #[test]
    fn every_logo_has_the_same_sheep_as_the_app_icon() {
        let icon = include_str!("../../../apps/desktop/app-icon.svg");
        let sheep = icon.split(" d=\"").nth(1).unwrap().split('"').next();
        let files = ALL.iter().flat_map(|logo| logo.files());
        let pictures = files.filter(|(name, _)| name.ends_with(".svg"));
        for (name, content) in pictures {
            let text = std::str::from_utf8(content).unwrap();
            assert!(
                text.contains(sheep.unwrap()),
                "{name}: pnpm --filter desktop icons:logo"
            );
        }
    }
}
