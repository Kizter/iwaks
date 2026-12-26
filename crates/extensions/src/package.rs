//! `.iwx`: a ZIP with `manifest.json`, `index.js` and perhaps `icon.png`.
//! Mornye's `.sflx` is the same with a few more files, which are not used.

use std::io::{Cursor, Read};

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::{ExtensionError, Manifest, RegistryEntry};

/// Largest `.iwx` worth downloading.
pub const MAX_PACKAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_SCRIPT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_ICON_BYTES: u64 = 256 * 1024;
const MAX_ICON_SIDE: u32 = 1024;
/// Skipped, not read, in a package made for Mornye.
const MORNYE_EXTRAS: [&str; 4] = ["LICENSE", "COPYING", "NOTICE", "icon.jpg"];

/// A package that passed every check. It is held in memory and written out
/// under names Iwaks chooses, so no path in the ZIP ever reaches the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub manifest: Manifest,
    pub script: String,
    /// A PNG.
    pub icon: Option<Vec<u8>>,
}

impl Package {
    /// Check a downloaded file against the registry entry it was offered as.
    pub fn open(bytes: &[u8], entry: &RegistryEntry) -> Result<Self, ExtensionError> {
        if bytes.len() > MAX_PACKAGE_BYTES {
            return Err(bad("it is too large"));
        }
        // Before anything in it is read.
        if sha256(bytes) != entry.sha256 {
            return Err(ExtensionError::WrongChecksum);
        }

        let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| bad("it is not a ZIP"))?;
        let (mut manifest, mut script, mut icon) = (None, None, None);
        let mut extra = None;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(|_| bad("it cannot be unpacked"))?;
            let name = file
                .name()
                .map_err(|_| bad("a file name in it is damaged"))?
                .into_owned();
            let (slot, limit) = match name.as_str() {
                "manifest.json" => (&mut manifest, MAX_MANIFEST_BYTES),
                "index.js" => (&mut script, MAX_SCRIPT_BYTES),
                "icon.png" => (&mut icon, MAX_ICON_BYTES),
                other if MORNYE_EXTRAS.contains(&other) => {
                    extra = Some(name);
                    continue;
                }
                _ => return Err(does_not_belong(&name)),
            };
            // Counted while unpacking: the size in the ZIP can be a lie.
            let mut data = Vec::new();
            (&mut file)
                .take(limit + 1)
                .read_to_end(&mut data)
                .map_err(|_| bad(format!("{name} is damaged")))?;
            if data.len() as u64 > limit {
                return Err(bad(format!("{name} is too large")));
            }
            *slot = Some(data);
        }

        let manifest = manifest.ok_or_else(|| bad("manifest.json is missing"))?;
        let manifest = Manifest::from_package(&manifest)?;
        if let Some(name) = extra.filter(|_| manifest.mornye.is_none()) {
            return Err(does_not_belong(&name));
        }
        if manifest.id != entry.id || manifest.version != entry.version {
            return Err(bad(format!(
                "it contains {} {}, but the repo offered {} {}",
                manifest.id, manifest.version, entry.id, entry.version
            )));
        }
        let script = String::from_utf8(script.ok_or_else(|| bad("index.js is missing"))?)
            .map_err(|_| bad("index.js is not UTF-8 text"))?;
        if icon.as_deref().is_some_and(|i| !is_small_png(i)) {
            return Err(bad(format!(
                "icon.png is not a PNG of at most {MAX_ICON_SIDE}x{MAX_ICON_SIDE}"
            )));
        }
        Ok(Self {
            manifest,
            script,
            icon,
        })
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads the size from the header: a tiny file can unpack to a huge picture.
fn is_small_png(bytes: &[u8]) -> bool {
    let side = |at: usize| {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let fits = |side: Option<u32>| side.is_some_and(|s| (1..=MAX_ICON_SIDE).contains(&s));
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && bytes.get(12..16) == Some(b"IHDR")
        && fits(side(16))
        && fits(side(20))
}

fn does_not_belong(name: &str) -> ExtensionError {
    bad(format!("{name:?} does not belong in it"))
}

fn bad(reason: impl Into<String>) -> ExtensionError {
    ExtensionError::BadPackage(reason.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::zip;
    use crate::Registry;
    use serde_json::json;

    const SCRIPT: &[u8] = b"function search() {}";

    fn manifest() -> Vec<u8> {
        json!({
            "id": "demo", "name": "Demo", "version": "1.2.0",
            "apiVersion": 1, "domains": ["example.org"]
        })
        .to_string()
        .into_bytes()
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png
    }

    /// The registry entry that offers exactly these bytes as `demo 1.2.0`.
    fn offer(bytes: &[u8]) -> RegistryEntry {
        let registry = json!({
            "format": "iwaks-registry", "version": 1, "name": "Test",
            "extensions": [{
                "id": "demo", "name": "Demo", "version": "1.2.0",
                "url": "https://example.org/demo.iwx", "sha256": sha256(bytes).to_uppercase()
            }]
        });
        Registry::parse(registry.to_string().as_bytes())
            .unwrap()
            .extensions
            .remove(0)
    }

    fn open(bytes: &[u8]) -> Result<Package, ExtensionError> {
        Package::open(bytes, &offer(bytes))
    }

    /// The reason a ZIP with these files is refused.
    fn refusal(files: &[(&str, &[u8])]) -> String {
        match open(&zip(files)) {
            Err(ExtensionError::BadPackage(reason)) => reason,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn opens_a_good_package() {
        let icon = png(128, 128);
        let package = open(&zip(&[
            ("manifest.json", &manifest()),
            ("index.js", SCRIPT),
            ("icon.png", &icon),
        ]))
        .unwrap();
        assert_eq!(package.manifest.id.as_str(), "demo");
        assert_eq!(package.script.as_bytes(), SCRIPT);
        assert_eq!(package.icon, Some(icon));

        let plain = open(&zip(&[
            ("index.js", SCRIPT),
            ("manifest.json", &manifest()),
        ]));
        assert_eq!(plain.unwrap().icon, None);
    }

    #[test]
    fn one_changed_byte_is_a_wrong_checksum() {
        let mut bytes = zip(&[("manifest.json", &manifest()), ("index.js", SCRIPT)]);
        let entry = offer(&bytes);
        bytes[40] ^= 1;
        assert_eq!(
            Package::open(&bytes, &entry),
            Err(ExtensionError::WrongChecksum)
        );
    }

    #[test]
    fn refuses_every_other_entry() {
        for name in [
            "../index.js",
            "..\\index.js",
            "/index.js",
            "C:\\index.js",
            "./index.js",
            "INDEX.JS",
            "lib/index.js",
            "lib/",
            "setup.exe",
            "index.js\0.txt",
            "LICENSE",
            "icon.jpg",
        ] {
            let reason = refusal(&[
                ("manifest.json", &manifest()),
                ("index.js", SCRIPT),
                (name, b"x"),
            ]);
            assert!(reason.contains("does not belong"), "{name:?}: {reason}");
        }
    }

    #[test]
    fn stops_unpacking_at_the_limit() {
        // 50 MB of zeros packs into a few KB.
        let bomb = vec![0; 50 * 1024 * 1024];
        for name in ["index.js", "manifest.json", "icon.png"] {
            let packed = zip(&[(name, &bomb)]);
            assert!(packed.len() < MAX_PACKAGE_BYTES);
            assert_eq!(
                open(&packed),
                Err(bad(format!("{name} is too large"))),
                "{name}"
            );
        }
        assert!(open(&vec![0; MAX_PACKAGE_BYTES + 1]).is_err());
    }

    #[test]
    fn refuses_missing_or_damaged_parts() {
        let manifest = manifest();
        assert!(refusal(&[("index.js", SCRIPT)]).contains("manifest.json is missing"));
        assert!(refusal(&[("manifest.json", &manifest)]).contains("index.js is missing"));
        assert!(
            refusal(&[("manifest.json", &manifest), ("index.js", b"\xFF\xFE")])
                .contains("not UTF-8")
        );
        for icon in [png(1025, 10), png(10, 0), b"<svg/>".to_vec(), Vec::new()] {
            let reason = refusal(&[
                ("manifest.json", &manifest),
                ("index.js", SCRIPT),
                ("icon.png", &icon),
            ]);
            assert!(reason.contains("icon.png"), "{reason}");
        }
        assert_eq!(open(b"not a zip"), Err(bad("it is not a ZIP")));

        let whole = zip(&[("manifest.json", &manifest), ("index.js", SCRIPT)]);
        for end in 0..whole.len() {
            assert!(open(&whole[..end]).is_err(), "cut at {end}");
        }
    }

    #[test]
    fn the_package_must_be_the_one_offered() {
        let other = String::from_utf8(manifest())
            .unwrap()
            .replace("1.2.0", "1.1.0");
        let reason = refusal(&[("manifest.json", other.as_bytes()), ("index.js", SCRIPT)]);
        assert!(reason.contains("demo 1.1.0"), "{reason}");
    }
}
