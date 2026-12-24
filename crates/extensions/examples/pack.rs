//! Pack a folder of extensions into a repo that can be uploaded as it is.
//!
//! `cargo run -p iwaks-extensions --example pack -- <from> <to> <base url> <name>`
//!
//! `<from>` has one folder per extension, with `manifest.json`, `index.js` and
//! perhaps `icon.png`. `<to>` gets the `.iwx` files and `registry.json`.
//! `minAppVersion` in a manifest is copied to the registry.

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use iwaks_extensions::{Package, Registry};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [from, to, base, name] = args.as_slice() else {
        return Err("usage: pack <from> <to> <base url> <name>".into());
    };
    let to = Path::new(to);
    fs::create_dir_all(to)?;

    let mut folders: Vec<_> = fs::read_dir(from)?
        .map(|e| Ok(e?.path()))
        .collect::<Result<_>>()?;
    folders.retain(|f| f.join("manifest.json").is_file());
    folders.sort();

    let mut entries = Vec::new();
    let mut packages = Vec::new();
    for folder in &folders {
        let manifest: Value = serde_json::from_slice(&fs::read(folder.join("manifest.json"))?)?;
        let id = manifest["id"].as_str().ok_or("manifest.json has no id")?;
        let bytes = pack(folder)?;
        let hash = Sha256::digest(&bytes);
        let mut entry = json!({
            "id": id,
            "name": manifest["name"],
            "version": manifest["version"],
            "url": format!("{}/{}", base.trim_end_matches('/'), file_name(&manifest)?),
            "sha256": hash.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        });
        if let Some(min) = manifest.get("minAppVersion") {
            entry["minAppVersion"] = min.clone();
        }
        entries.push(entry);
        packages.push((file_name(&manifest)?, bytes));
    }
    let registry = serde_json::to_string_pretty(&json!({
        "format": "iwaks-registry", "version": 1, "name": name, "extensions": entries
    }))?;

    // Refuse to write anything Iwaks would refuse to read.
    let checked = Registry::parse(registry.as_bytes())?;
    for (entry, (_, bytes)) in checked.extensions.iter().zip(&packages) {
        Package::open(bytes, entry).map_err(|e| format!("{}: {e}", entry.id))?;
    }
    for (entry, (file, bytes)) in checked.extensions.iter().zip(&packages) {
        let file = to.join(file);
        if fs::read(&file).is_ok_and(|old| old != *bytes) {
            return Err(format!("{} changed; raise its version", entry.id).into());
        }
        fs::write(file, bytes)?;
        println!("{} {}", entry.id, entry.version);
    }
    fs::write(to.join("registry.json"), registry)?;
    Ok(())
}

/// With the version, so that a list cached somewhere still finds its own files.
fn file_name(manifest: &Value) -> Result<String> {
    let id = manifest["id"].as_str().ok_or("manifest.json has no id")?;
    let version = manifest["version"]
        .as_str()
        .ok_or("manifest.json has no version")?;
    Ok(format!("{id}-{version}.iwx"))
}

fn pack(folder: &Path) -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["manifest.json", "index.js", "icon.png"] {
        let path = folder.join(name);
        if path.is_file() {
            // The default date is fixed, so the same files give the same hash.
            zip.start_file(name, SimpleFileOptions::default())?;
            zip.write_all(&fs::read(path)?)?;
        }
    }
    Ok(zip.finish()?.into_inner())
}
