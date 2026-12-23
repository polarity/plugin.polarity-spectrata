//! Personal analyzer preferences, independent of portable color themes and host state.
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const GAIN_RANGES: [u8; 4] = [3, 6, 12, 30];
pub const DEFAULT_GAIN_RANGE: u8 = 12;

pub fn gain_labels(range: u8) -> [&'static str; 5] {
    match range {
        3 => ["+3 dB", "+1.5 dB", "0 dB", "−1.5 dB", "−3 dB"],
        6 => ["+6 dB", "+3 dB", "0 dB", "−3 dB", "−6 dB"],
        30 => ["+30 dB", "+15 dB", "0 dB", "−15 dB", "−30 dB"],
        _ => ["+12 dB", "+6 dB", "0 dB", "−6 dB", "−12 dB"],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayFile {
    pub schema_version: u32,
    pub gain_range_db: u8,
}

impl Default for DisplayFile {
    fn default() -> Self {
        Self {
            schema_version: 1,
            gain_range_db: DEFAULT_GAIN_RANGE,
        }
    }
}

impl DisplayFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        use std::io::Read;
        let mut json = String::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(4097).read_to_string(&mut json))
            .map_err(|e| format!("Could not read display settings: {e}"))?;
        if json.len() > 4096 {
            return Err("Display settings exceed 4 KiB.".into());
        }
        let value: Self =
            serde_json::from_str(&json).map_err(|e| format!("Invalid display settings: {e}"))?;
        if value.schema_version != 1 || !GAIN_RANGES.contains(&value.gain_range_db) {
            return Err("Unsupported display settings version or gain range.".into());
        }
        Ok(value)
    }
}

/// Screen Y fraction: gain increase goes up, attenuation goes down.
pub fn gain_to_y(gain_db: f32, range_db: u8) -> f32 {
    (0.5 - gain_db / (2.0 * f32::from(range_db))).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_mapping_covers_every_range_and_clips() {
        for range in GAIN_RANGES {
            let r = f32::from(range);
            for (gain, y) in [
                (0.0, 0.5),
                (r, 0.0),
                (-r, 1.0),
                (r / 2.0, 0.25),
                (-r / 2.0, 0.75),
                (2.0 * r, 0.0),
                (-2.0 * r, 1.0),
            ] {
                assert_eq!(gain_to_y(gain, range), y);
            }
        }
        assert_eq!(gain_to_y(-6.0, 12), 0.75);
    }

    #[test]
    fn rejects_invalid_display_files_without_modifying_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("display.json");
        for json in [
            "{}",
            "broken",
            r#"{"schema_version":1,"gain_range_db":40}"#,
            r#"{"schema_version":2,"gain_range_db":12}"#,
        ] {
            std::fs::write(&path, json).unwrap();
            assert!(DisplayFile::read(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), json);
        }
    }
}
