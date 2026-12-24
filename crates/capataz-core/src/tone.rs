//! 効果音の設計図と、そこから音を作る処理。
//!
//! 設計図は AI が書く。値はすべて範囲に収め、コードやファイルは受け取らない。

use std::f64::consts::TAU;

use serde::Deserialize;

const RATE: u32 = 44_100;
/// 効果音の長さの上限（秒）
const MAX_SECONDS: f64 = 3.0;
const MAX_NOTES: usize = 24;
const MAX_NAME: usize = 40;
/// 大きすぎる音を避けるため、どの設計図でも最大の音量をここに揃える。
const PEAK: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    Saw,
    Noise,
}

/// 1つの音。時間は秒、高さは Hz、音量は 0〜1。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub wave: Wave,
    pub frequency: f64,
    /// 鳴り終わるときの高さ。同じなら高さは変わらない
    pub end_frequency: f64,
    pub start: f64,
    pub duration: f64,
    /// 鳴り始めてから最大の音量になるまで
    pub attack: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Recipe {
    pub name: String,
    pub notes: Vec<Note>,
}

/// AI に渡す、設計図の形。
pub fn recipe_schema() -> serde_json::Value {
    let number = || serde_json::json!({"type": "number"});
    let note = serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["wave", "frequency", "endFrequency", "start", "duration", "attack", "volume"],
        "properties": {
            "wave": {"type": "string", "enum": ["sine", "triangle", "square", "saw", "noise"]},
            "frequency": number(), "endFrequency": number(), "start": number(),
            "duration": number(), "attack": number(), "volume": number(),
        },
    });
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["name", "notes"],
        "properties": {"name": {"type": "string"}, "notes": {"type": "array", "items": note}},
    })
}

impl Recipe {
    /// 画面に出す、短い名前。
    pub fn title(&self) -> String {
        let line = self.name.lines().next().unwrap_or_default().trim();
        let visible = line.chars().filter(|letter| !letter.is_control());
        visible.take(MAX_NAME).collect()
    }

    /// WAV（モノラル、16ビット）。音が鳴らない設計図なら `None`
    pub fn to_wav(&self) -> Option<Vec<u8>> {
        let mut samples = Vec::new();
        for (index, note) in self.notes.iter().take(MAX_NOTES).enumerate() {
            note.add_to(&mut samples, index as u32 + 1);
        }
        let peak = samples
            .iter()
            .fold(0.0_f64, |peak, one| one.abs().max(peak));
        if peak < 1e-6 {
            return None;
        }
        let gain = PEAK / peak * f64::from(i16::MAX);
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|one| ((one * gain) as i16).to_le_bytes())
            .collect();
        Some([&header(u32::try_from(data.len()).ok()?)[..], &data].concat())
    }
}

impl Note {
    fn add_to(&self, samples: &mut Vec<f64>, seed: u32) {
        let start = self.start.clamp(0.0, MAX_SECONDS);
        let duration = self.duration.clamp(0.0, MAX_SECONDS - start);
        let attack = self.attack.clamp(0.002, duration.max(0.002));
        let volume = self.volume.clamp(0.0, 1.0);
        let from = self.frequency.clamp(30.0, 12_000.0);
        let ratio = self.end_frequency.clamp(30.0, 12_000.0) / from;

        let first = (start * f64::from(RATE)) as usize;
        let count = (duration * f64::from(RATE)) as usize;
        if samples.len() < first + count {
            samples.resize(first + count, 0.0);
        }
        let mut phase = 0.0;
        let mut noise = seed.wrapping_mul(2_654_435_761) | 1;
        for index in 0..count {
            let time = index as f64 / f64::from(RATE);
            let progress = time / duration;
            phase = (phase + from * ratio.powf(progress) / f64::from(RATE)).fract();
            let value = match self.wave {
                Wave::Sine => (phase * TAU).sin(),
                Wave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
                Wave::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                Wave::Saw => 2.0 * phase - 1.0,
                Wave::Noise => {
                    noise ^= noise << 13;
                    noise ^= noise >> 17;
                    noise ^= noise << 5;
                    f64::from(noise) / f64::from(u32::MAX) * 2.0 - 1.0
                }
            };
            // 鐘のように自然に消え、最後に「プツッ」と鳴らないようにする。
            let decay = (-4.0 * progress).exp() * (1.0 - progress).min(0.05) / 0.05;
            samples[first + index] += value * volume * (time / attack).min(1.0) * decay;
        }
    }
}

fn header(data: u32) -> [u8; 44] {
    let mut bytes = [0; 44];
    bytes[0..4].copy_from_slice(b"RIFF");
    bytes[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    bytes[8..16].copy_from_slice(b"WAVEfmt ");
    bytes[16..20].copy_from_slice(&16_u32.to_le_bytes());
    bytes[20..22].copy_from_slice(&1_u16.to_le_bytes());
    bytes[22..24].copy_from_slice(&1_u16.to_le_bytes());
    bytes[24..28].copy_from_slice(&RATE.to_le_bytes());
    bytes[28..32].copy_from_slice(&(RATE * 2).to_le_bytes());
    bytes[32..34].copy_from_slice(&2_u16.to_le_bytes());
    bytes[34..36].copy_from_slice(&16_u16.to_le_bytes());
    bytes[36..40].copy_from_slice(b"data");
    bytes[40..44].copy_from_slice(&data.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(wave: Wave) -> Note {
        Note {
            wave,
            frequency: 880.0,
            end_frequency: 880.0,
            start: 0.0,
            duration: 0.2,
            attack: 0.01,
            volume: 1.0,
        }
    }

    fn render(notes: Vec<Note>) -> Option<Vec<i16>> {
        let name = "見本".into();
        let wav = Recipe { name, notes }.to_wav()?;
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(
            wav.len() - 44,
            u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize
        );
        let (samples, _) = wav[44..].as_chunks::<2>();
        Some(samples.iter().map(|one| i16::from_le_bytes(*one)).collect())
    }

    #[test]
    fn every_wave_makes_a_sound_of_the_same_loudness() {
        for wave in [
            Wave::Sine,
            Wave::Triangle,
            Wave::Square,
            Wave::Saw,
            Wave::Noise,
        ] {
            let quiet = Note {
                volume: 0.05,
                ..note(wave)
            };
            for sound in [note(wave), quiet] {
                let samples = render(vec![sound]).unwrap();
                assert_eq!(samples.len(), 8820);
                let peak = samples.iter().map(|one| one.unsigned_abs()).max().unwrap();
                assert!((16_000..=16_500).contains(&peak), "{wave:?} {peak}");
                assert!(samples.last().unwrap().abs() < 200, "{wave:?}");
            }
        }
    }

    #[test]
    fn extreme_values_are_kept_within_limits() {
        let extreme = Note {
            frequency: -1e300,
            end_frequency: 1e300,
            start: 2.9,
            duration: 1e9,
            attack: -5.0,
            volume: 1e9,
            wave: Wave::Saw,
        };
        let samples = render(vec![extreme; 1000]).unwrap();
        assert!(samples.len() <= 3 * RATE as usize);
    }

    #[test]
    fn a_silent_recipe_is_refused() {
        assert_eq!(render(vec![]), None);
        assert_eq!(
            render(vec![Note {
                volume: 0.0,
                ..note(Wave::Sine)
            }]),
            None
        );
        assert_eq!(
            render(vec![Note {
                start: 9.0,
                ..note(Wave::Sine)
            }]),
            None
        );
    }

    #[test]
    fn the_name_is_one_short_line() {
        let name = format!("\u{7}鐘{}\n2行目", "あ".repeat(60));
        let title = Recipe {
            name,
            notes: vec![],
        }
        .title();
        assert_eq!(title.chars().count(), 40);
        assert!(title.starts_with("鐘あ"));
    }
}
