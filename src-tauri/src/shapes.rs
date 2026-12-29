//! Storing the sound settings: one [`Shape`] for each output device, and the
//! presets of the user (1.6.0).
//!
//! What 1.5.0 stored stays where it is and in its form, so that it can still
//! open the library: the curve with 10 bands in `player.settings`, and
//! `player.eq_presets`.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use iwaks_library::db::Library;
use iwaks_library::persist::EqPreset;
use iwaks_player::eq_import;
use iwaks_player::shape::{Imported, Shape};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::{open_lib, player, AppState, PLAYER_UNAVAILABLE};

const SETTING_SHAPES: &str = "sound.shapes.v1";
/// A copy of what could not be read, before it was replaced.
const SETTING_UNREAD: &str = "sound.shapes.unread";
const SETTING_PRESETS: &str = "sound.presets.v1";

/// Each entry on its own: one Iwaks can't read does not cost the others.
type Stored = BTreeMap<String, Value>;

/// libmpv calls the system default `auto`.
pub(crate) fn key(device: &str) -> &str {
    if device == "auto" {
        ""
    } else {
        device
    }
}

fn parse(raw: Option<&str>) -> Stored {
    read_all(raw).unwrap_or_default()
}

/// `None` when something is there and can't be read.
fn read_all(raw: Option<&str>) -> Option<Stored> {
    raw.map_or(Some(Stored::new()), |raw| serde_json::from_str(raw).ok())
}

/// Whether 1.6.0 or later was used before.
pub fn exist(db_path: &Path) -> bool {
    crate::read_setting(db_path, SETTING_SHAPES).is_some()
}

/// The sound of this device, if it has one of its own.
pub fn load(db_path: &Path, device: &str) -> Option<Shape> {
    let raw = crate::read_setting(db_path, SETTING_SHAPES);
    let value = parse(raw.as_deref()).remove(key(device))?;
    match serde_json::from_value::<Shape>(value) {
        Ok(shape) => Some(shape.tidied()),
        Err(e) => {
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("sound settings of a device not read: {e}"),
            );
            None
        }
    }
}

/// What can't be read may belong to a newer Iwaks. It stays until the user
/// changes the sound of that device (`edited`), and then as a copy.
pub fn save(lib: &Library, device: &str, shape: &Shape, edited: bool) -> Result<(), String> {
    let raw = lib.setting(SETTING_SHAPES).map_err(|e| e.to_string())?;
    let all = read_all(raw.as_deref());
    let entry = all.as_ref().and_then(|all| all.get(key(device)));
    let readable = all.is_some()
        && entry.is_none_or(|value| serde_json::from_value::<Shape>(value.clone()).is_ok());
    if !readable {
        if !edited {
            return Ok(());
        }
        let before = lib.setting(SETTING_UNREAD).map_err(|e| e.to_string())?;
        let mut copy = parse(before.as_deref());
        match entry {
            Some(value) => copy.insert(key(device).to_string(), value.clone()),
            None => copy.insert("everything".into(), raw.into()),
        };
        let copy = serde_json::to_string(&copy).map_err(|e| e.to_string())?;
        lib.set_setting(SETTING_UNREAD, &copy)
            .map_err(|e| e.to_string())?;
    }
    let mut all = all.unwrap_or_default();
    let value = serde_json::to_value(shape).map_err(|e| e.to_string())?;
    if all.get(key(device)) == Some(&value) {
        return Ok(());
    }
    all.insert(key(device).to_string(), value);
    let raw = serde_json::to_string(&all).map_err(|e| e.to_string())?;
    lib.set_setting(SETTING_SHAPES, &raw)
        .map_err(|e| e.to_string())
}

/// Before another device is used: what was changed a moment ago is not lost.
pub fn save_before_leaving(db_path: &Path, device: &str, shape: &Shape) {
    let saved = Library::open(&db_path.to_string_lossy())
        .map_err(|e| e.to_string())
        .and_then(|lib| save(&lib, device, shape, false));
    if let Err(e) = saved {
        iwaks_log::line(
            iwaks_log::Level::Warn,
            &format!("sound settings not saved: {e}"),
        );
    }
}

/// A preset of the user: a curve for some number of bands, or an imported one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    name: String,
    #[serde(flatten)]
    curve: Curve,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Curve {
    Imported { imported: Imported },
    Bands { preamp: f64, gains: Vec<f64> },
}

impl From<EqPreset> for Preset {
    fn from(old: EqPreset) -> Self {
        Self {
            name: old.name,
            curve: Curve::Bands {
                preamp: old.preamp,
                gains: old.gains,
            },
        }
    }
}

fn presets(lib: &Library) -> Result<Vec<Preset>, String> {
    match lib.setting(SETTING_PRESETS).map_err(|e| e.to_string())? {
        Some(raw) => serde_json::from_str(&raw).map_err(|e| e.to_string()),
        // The first time: the ones from before 1.6.0.
        None => {
            let old = lib.load_eq_presets().map_err(|e| e.to_string())?;
            Ok(old.into_iter().map(Preset::from).collect())
        }
    }
}

/// The user's saved presets (empty when none have been saved).
#[tauri::command(async)]
pub fn get_sound_presets(state: State<'_, AppState>) -> Result<Vec<Preset>, String> {
    presets(&open_lib(&state)?)
}

/// Replace the user's saved presets. The ones that come with Iwaks live in the
/// page and are not stored.
#[tauri::command(async)]
pub fn set_sound_presets(presets: Vec<Preset>, state: State<'_, AppState>) -> Result<(), String> {
    let raw = serde_json::to_string(&presets).map_err(|e| e.to_string())?;
    open_lib(&state)?
        .set_setting(SETTING_PRESETS, &raw)
        .map_err(|e| e.to_string())
}

/// Equalizer, tone, balance and dynamics for `device`, if it is still in use.
#[tauri::command]
pub fn set_shape(shape: Shape, device: String, state: State<'_, AppState>) -> Result<(), String> {
    player(&state)
        .ok_or_else(|| PLAYER_UNAVAILABLE.to_string())?
        .set_shape_for(&device, &shape);
    state.persist.touch_shape(device);
    Ok(())
}

/// Let the user pick a preset file and read it. The page never names a path.
/// `None` when the user changed their mind.
#[tauri::command(async)]
pub fn import_eq_preset(app: AppHandle) -> Result<Option<Imported>, String> {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Import an equalizer preset")
        .add_filter("Equalizer APO or AutoEq preset", &["txt"]);
    if let Some(main) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&main);
    }
    let Some(file) = dialog.blocking_pick_file() else {
        return Ok(None);
    };
    let path = file.into_path().map_err(|e| e.to_string())?;
    read_preset(&path).map(Some)
}

fn read_preset(path: &Path) -> Result<Imported, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(eq_import::MOST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("The file can't be read: {e}"))?;
    if bytes.len() as u64 > eq_import::MOST_BYTES {
        return Err("This file is too large for a preset.".into());
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    // AutoEq calls all of its files "<headphones> ParametricEQ".
    let name = name.trim_end_matches("ParametricEQ").trim();
    let name = if name.is_empty() { "Imported" } else { name };
    eq_import::parse(name, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Db(std::path::PathBuf);

    impl Db {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("iwaks-{name}-{}.db", std::process::id()));
            let _ = std::fs::remove_file(&path);
            Self(path)
        }
        fn lib(&self) -> Library {
            Library::open(&self.0.to_string_lossy()).unwrap()
        }
    }

    impl Drop for Db {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn bass(db: f64) -> Shape {
        Shape {
            bass: db,
            ..Shape::default()
        }
    }

    #[test]
    fn every_device_has_its_own_sound() {
        let db = Db::new("shapes");
        assert_eq!(load(&db.0, "dac"), None);
        save(&db.lib(), "dac", &bass(3.0), true).unwrap();
        save(&db.lib(), "auto", &bass(-2.0), true).unwrap();
        assert_eq!(load(&db.0, "dac"), Some(bass(3.0)));
        assert_eq!(load(&db.0, ""), Some(bass(-2.0)), "the system default");
        assert_eq!(load(&db.0, "other"), None);
    }

    #[test]
    fn an_entry_that_cannot_be_read_costs_nothing_else() {
        let db = Db::new("shapes-odd");
        let raw = r#"{"new":{"bands":"many"},"dac":{"bass":3.0,"later":true}}"#;
        db.lib().set_setting(SETTING_SHAPES, raw).unwrap();
        assert_eq!(load(&db.0, "new"), None);
        assert_eq!(load(&db.0, "dac"), Some(bass(3.0)));
        save_before_leaving(&db.0, "new", &bass(1.0));
        save(&db.lib(), "third", &bass(2.0), false).unwrap();
        let after = parse(db.lib().setting(SETTING_SHAPES).unwrap().as_deref());
        assert_eq!(after["new"], serde_json::json!({"bands": "many"}));
        assert_eq!(after.len(), 3);

        // Changed by the user, so theirs from now on.
        save(&db.lib(), "new", &bass(1.0), true).unwrap();
        assert_eq!(load(&db.0, "new"), Some(bass(1.0)));
        let copy = db.lib().setting(SETTING_UNREAD).unwrap().unwrap();
        assert_eq!(copy, r#"{"new":{"bands":"many"}}"#);

        db.lib().set_setting(SETTING_SHAPES, "[1]").unwrap();
        save(&db.lib(), "dac", &bass(1.0), false).unwrap();
        assert_eq!(db.lib().setting(SETTING_SHAPES).unwrap().unwrap(), "[1]");
        save(&db.lib(), "dac", &bass(1.0), true).unwrap();
        let copy = db.lib().setting(SETTING_UNREAD).unwrap().unwrap();
        assert!(copy.contains("[1]") && copy.contains("many"), "both kept");
        assert_eq!(load(&db.0, "dac"), Some(bass(1.0)));
    }

    #[test]
    fn old_presets_appear_until_the_new_list_is_stored() {
        let db = Db::new("presets");
        let old = EqPreset {
            name: "Mine".into(),
            preamp: -2.0,
            gains: vec![1.0; 10],
        };
        db.lib()
            .save_eq_presets(std::slice::from_ref(&old))
            .unwrap();
        assert_eq!(presets(&db.lib()).unwrap(), [Preset::from(old.clone())]);

        let raw = r#"[{"name":"Wide","preamp":0.0,"gains":[1.0,2.0,3.0,4.0,5.0]},
            {"name":"HD","imported":{"name":"HD","preamp":-6.1,"filters":[]}}]"#;
        db.lib().set_setting(SETTING_PRESETS, raw).unwrap();
        let list = presets(&db.lib()).unwrap();
        assert_eq!(list.len(), 2);
        assert!(matches!(list[1].curve, Curve::Imported { .. }));
        let again = serde_json::to_string(&list).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Preset>>(&again).unwrap(), list);
        assert_eq!(db.lib().load_eq_presets().unwrap(), [old], "left for 1.5.0");
    }

    #[test]
    fn a_preset_is_named_after_its_file() {
        let dir = std::env::temp_dir().join(format!("iwaks-import-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Sennheiser HD 650 ParametricEQ.txt");
        std::fs::write(&file, "Filter 1: ON PK Fc 100 Hz Gain 1 dB Q 1").unwrap();
        assert_eq!(read_preset(&file).unwrap().name, "Sennheiser HD 650");
        std::fs::write(&file, vec![b'#'; 1024 * 1024]).unwrap();
        assert!(read_preset(&file).unwrap_err().contains("too large"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(read_preset(&file).unwrap_err().contains("can't be read"));
    }
}
