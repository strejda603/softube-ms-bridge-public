//! First-run import of the settings and presets written by the Electron app (2.x and older).
//! That app kept them in `<user config dir>/Softube Console 1 MS Bridge/`; this one keeps them
//! under Tauri's `app_config_dir()`. The old files are only read, never changed.

use crate::presets::PresetPayload;
use bridge_config::{BridgeConfigPatch, RuntimeConfig};
use serde::Deserialize;
use std::path::Path;

/// Folder name the Electron app set as its `userData`, inside the user config directory.
pub const LEGACY_APP_DIR_NAME: &str = "Softube Console 1 MS Bridge";

/// What an import did. Default (all empty) means there was nothing to do.
#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    pub config: bool,
    pub presets: usize,
    pub errors: Vec<String>,
}

/// An Electron preset file: name and time sit under `meta`, and the config may be partial.
#[derive(Deserialize)]
struct LegacyPreset {
    meta: LegacyPresetMeta,
    config: BridgeConfigPatch,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegacyPresetMeta {
    name: String,
    #[serde(default)]
    saved_at: String,
}

fn config_from_patch(patch: &BridgeConfigPatch) -> RuntimeConfig {
    let mut config = RuntimeConfig::default();
    bridge_config::apply_patch(&mut config, patch);
    config
}

fn import_config(legacy_dir: &Path, config_dir: &Path, report: &mut ImportReport) {
    let source = bridge_config::config_file_path(legacy_dir);
    let target = bridge_config::config_file_path(config_dir);
    if target.exists() || !source.exists() {
        return;
    }
    let Some(patch) = bridge_config::load_config_file(&source) else {
        report
            .errors
            .push(format!("could not read {}", source.display()));
        return;
    };
    let saved = std::fs::create_dir_all(config_dir)
        .and_then(|_| bridge_config::save_config_file(&target, &config_from_patch(&patch)));
    match saved {
        Ok(()) => report.config = true,
        Err(e) => report
            .errors
            .push(format!("could not write {}: {e}", target.display())),
    }
}

fn convert_preset(source: &Path, target: &Path) -> std::io::Result<()> {
    let legacy: LegacyPreset = serde_json::from_str(&std::fs::read_to_string(source)?)?;
    let payload = PresetPayload {
        name: legacy.meta.name,
        saved_at: legacy.meta.saved_at,
        config: config_from_patch(&legacy.config),
    };
    let json = serde_json::to_string_pretty(&payload)?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(target, json)
}

/// Presets are imported only while the new app has no presets folder, so a preset deleted
/// later does not come back.
fn import_presets(legacy_dir: &Path, config_dir: &Path, report: &mut ImportReport) {
    let target_dir = config_dir.join("presets");
    if target_dir.exists() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(legacy_dir.join("presets")) else {
        return;
    };
    for source in entries.flatten().map(|entry| entry.path()) {
        if source.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(file_name) = source.file_name() else {
            continue;
        };
        match convert_preset(&source, &target_dir.join(file_name)) {
            Ok(()) => report.presets += 1,
            Err(e) => report
                .errors
                .push(format!("could not import {}: {e}", source.display())),
        }
    }
}

/// Copies whatever the new app does not have yet from the Electron app's folder.
pub fn import_legacy_settings(legacy_dir: &Path, config_dir: &Path) -> ImportReport {
    let mut report = ImportReport::default();
    import_config(legacy_dir, config_dir, &mut report);
    import_presets(legacy_dir, config_dir, &mut report);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presets::{list_presets_in_dir, load_preset_from_dir};
    use bridge_config::{RuntimeConfig, TrackOrderEntry};
    use std::path::PathBuf;

    /// Returns (legacy dir, new config dir) under a fresh temp root.
    fn dirs(unique: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("bridge_tauri_legacy_test_{unique}"));
        std::fs::remove_dir_all(&root).ok();
        (root.join("old"), root.join("new"))
    }

    fn write(path: PathBuf, contents: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn load_config(config_dir: &Path) -> RuntimeConfig {
        let mut config = RuntimeConfig::default();
        let patch = bridge_config::load_config_file(&bridge_config::config_file_path(config_dir))
            .expect("config file should exist and parse");
        bridge_config::apply_patch(&mut config, &patch);
        config
    }

    const OLD_CONFIG: &str = r#"{
        "mixingStationWsUrl": "ws://10.0.0.5:8080",
        "inputCount": 32,
        "busCount": 16,
        "inputTrackOrder": [16, [14, 15]],
        "c1SendToMsBusNumber": [5, 2, 3, 7, 9, 13]
    }"#;

    const OLD_PRESET: &str = r#"{
        "meta": { "name": "Show A", "savedAt": "2026-04-30T15:12:24.712Z" },
        "config": { "metering2IntervalMs": 50, "busCount": 16 }
    }"#;

    #[test]
    fn imports_config_and_presets_on_first_run() {
        let (old, new) = dirs("first_run");
        write(old.join("bridge-config.json"), OLD_CONFIG);
        write(old.join("presets/Show A.json"), OLD_PRESET);

        let report = import_legacy_settings(&old, &new);

        assert!(report.config);
        assert_eq!(report.presets, 1);
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        let config = load_config(&new);
        assert_eq!(config.mixing_station_ws_url, "ws://10.0.0.5:8080");
        assert_eq!(
            config.input_track_order,
            vec![TrackOrderEntry::Single(16), TrackOrderEntry::Pair(14, 15)]
        );
        assert_eq!(config.c1_send_to_ms_bus_number, vec![5, 2, 3, 7, 9, 13]);

        let preset = load_preset_from_dir(&new.join("presets"), "Show A.json").unwrap();
        assert_eq!(preset.name, "Show A");
        assert_eq!(preset.saved_at, "2026-04-30T15:12:24.712Z");
        assert_eq!(preset.config.metering2_interval_ms, 50);
    }

    #[test]
    fn never_overwrites_settings_the_new_app_already_has() {
        let (old, new) = dirs("existing");
        write(old.join("bridge-config.json"), OLD_CONFIG);
        write(old.join("presets/Show A.json"), OLD_PRESET);
        write(new.join("bridge-config.json"), r#"{"logJson": true}"#);
        std::fs::create_dir_all(new.join("presets")).unwrap();

        let report = import_legacy_settings(&old, &new);

        assert_eq!(report, ImportReport::default());
        assert_eq!(
            std::fs::read_to_string(new.join("bridge-config.json")).unwrap(),
            r#"{"logJson": true}"#
        );
        assert!(list_presets_in_dir(&new.join("presets"))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn does_nothing_without_an_old_installation() {
        let (old, new) = dirs("no_old");

        assert_eq!(import_legacy_settings(&old, &new), ImportReport::default());
        assert!(!new.join("bridge-config.json").exists());
        assert!(!new.join("presets").exists());
    }

    #[test]
    fn skips_unreadable_files_and_imports_the_rest() {
        let (old, new) = dirs("corrupt");
        write(old.join("bridge-config.json"), "not json");
        write(old.join("presets/Broken.json"), "not json");
        write(old.join("presets/Show A.json"), OLD_PRESET);

        let report = import_legacy_settings(&old, &new);

        assert!(!report.config);
        assert_eq!(report.presets, 1);
        assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
        assert!(!new.join("bridge-config.json").exists());
    }
}
