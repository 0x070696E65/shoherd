//! はじめから選べるアイコンと効果音。設計図は `presets/` にあり、公式サイトの見本にも使う。

use serde::{Deserialize, Serialize};

use crate::icon::{IconDesign, Part};
use crate::tone::{Note, Recipe};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconPreset {
    Dog,
    Penguin,
    Rocket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoundPreset {
    Xylophone,
    Bell,
    Fanfare,
}

#[derive(Deserialize)]
struct Icons {
    dog: Vec<Part>,
    penguin: Vec<Part>,
    rocket: Vec<Part>,
}

#[derive(Deserialize)]
struct Sounds {
    xylophone: Vec<Note>,
    bell: Vec<Note>,
    fanfare: Vec<Note>,
}

impl IconPreset {
    pub const ALL: [Self; 3] = [Self::Dog, Self::Penguin, Self::Rocket];

    pub fn design(self) -> Option<IconDesign> {
        let icons: Icons =
            serde_json::from_str(include_str!("../../../presets/icons.json")).ok()?;
        let (name, parts) = match self {
            Self::Dog => ("犬", icons.dog),
            Self::Penguin => ("ペンギン", icons.penguin),
            Self::Rocket => ("ロケット", icons.rocket),
        };
        let name = name.into();
        Some(IconDesign { name, parts })
    }
}

impl SoundPreset {
    pub const ALL: [Self; 3] = [Self::Xylophone, Self::Bell, Self::Fanfare];

    /// WAV のファイルの名前。
    pub fn file_name(self) -> &'static str {
        match self {
            Self::Xylophone => "xylophone.wav",
            Self::Bell => "bell.wav",
            Self::Fanfare => "fanfare.wav",
        }
    }

    pub fn to_wav(self) -> Option<Vec<u8>> {
        let sounds: Sounds =
            serde_json::from_str(include_str!("../../../presets/sounds.json")).ok()?;
        let (name, notes) = match self {
            Self::Xylophone => ("木琴", sounds.xylophone),
            Self::Bell => ("鈴", sounds.bell),
            Self::Fanfare => ("ゲームクリア", sounds.fanfare),
        };
        let name = name.into();
        Recipe { name, notes }.to_wav()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon::IconArt;

    #[test]
    fn every_preset_can_be_drawn_and_moves() {
        for preset in IconPreset::ALL {
            let art = IconArt::new(&preset.design().unwrap()).unwrap();
            assert_ne!(art.alpha(0.0, 36), art.alpha(0.3, 36), "{preset:?}");
        }
    }

    #[test]
    fn every_preset_can_be_heard() {
        for preset in SoundPreset::ALL {
            assert!(preset.to_wav().unwrap().len() > 10_000, "{preset:?}");
        }
    }
}
