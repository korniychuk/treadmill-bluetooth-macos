//! Read or change battery discovery without opening a BLE adapter.

use anyhow::Result;
use clap::Subcommand;

use super::common::{highlight_config, zone_hold_config_path};
use crate::config;

#[derive(Subcommand)]
pub(crate) enum BatteryScanAction {
    /// Allow discovery on battery as well as on AC.
    On,
    /// Pause discovery on battery without interrupting a connected session.
    Off,
}

pub(crate) fn run_battery_scan(action: Option<BatteryScanAction>) -> Result<()> {
    let enabled = match action {
        Some(action) => {
            let enabled = matches!(action, BatteryScanAction::On);
            let path = zone_hold_config_path()?;
            config::upsert_top_level_key(&path, config::SCAN_ON_BATTERY_KEY, &enabled.to_string())?;
            enabled
        }
        None => config::load_scan_on_battery(),
    };
    print_setting(enabled);
    Ok(())
}

pub(super) fn print_setting(enabled: bool) {
    println!(
        "battery scan: {}",
        highlight_config(if enabled { "on" } else { "off" })
    );
}
