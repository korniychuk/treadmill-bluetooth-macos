//! Opt-in treadmill discovery while running on battery.

use std::path::Path;

use tracing::warn;

use super::file::{config_path, read_config_value};

pub const SCAN_ON_BATTERY_KEY: &str = "scan_on_battery";
pub const DEFAULT_SCAN_ON_BATTERY: bool = false;

#[derive(Debug, PartialEq, Eq)]
enum ScanOnBatterySetting {
    Configured(bool),
    Invalid,
    Unset,
}

fn read_scan_on_battery(path: &Path) -> ScanOnBatterySetting {
    let Some(config) = read_config_value(path) else {
        warn!(path = %path.display(), "cannot read or parse TOML for scan_on_battery — using default");
        return ScanOnBatterySetting::Invalid;
    };
    match config.get(SCAN_ON_BATTERY_KEY) {
        Some(toml::Value::Boolean(b)) => ScanOnBatterySetting::Configured(*b),
        Some(value) => {
            warn!(path = %path.display(), %value, "expected a boolean for scan_on_battery — using default");
            ScanOnBatterySetting::Invalid
        }
        None => ScanOnBatterySetting::Unset,
    }
}

/// The daemon calls this only at startup or after a config mtime change.
pub fn load_scan_on_battery() -> bool {
    if let Some(path) = config_path()
        && path.exists()
        && let ScanOnBatterySetting::Configured(enabled) = read_scan_on_battery(&path)
    {
        return enabled;
    }
    DEFAULT_SCAN_ON_BATTERY
}

#[cfg(test)]
mod tests {
    use super::ScanOnBatterySetting::*;
    use super::*;

    #[test]
    fn read_scan_on_battery_distinguishes_settings() {
        let dir = std::env::temp_dir().join(format!("tm-battery-{}", std::process::id()));
        let path = dir.join("config.toml");
        for (input, expected) in [
            ("scan_on_battery = true", Configured(true)),
            ("scan_on_battery = false", Configured(false)),
            ("goals = [8000]", Unset),
            ("scan_on_battery = 'yes'", Invalid),
            ("scan_on_battery =", Invalid),
        ] {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, input).unwrap();
            let setting = read_scan_on_battery(&path);
            std::fs::remove_file(&path).unwrap();
            std::fs::remove_dir(&dir).unwrap();
            assert_eq!(setting, expected, "{input}");
        }
    }
}
