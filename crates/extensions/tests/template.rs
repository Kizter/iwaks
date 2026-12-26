//! `docs/extension-template` is what others start from, so it has to work in
//! the real engine, and what its own tool packs has to be accepted.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use iwaks_extensions::runner::Runner;
use iwaks_extensions::sandbox::Storage;
use iwaks_extensions::store::Runnable;
use iwaks_extensions::{Package, Registry};

const FILES: [&str; 5] = [
    "extensions/my-music/index.js",
    "extensions/my-music/manifest.json",
    "package.json",
    "repo.json",
    "tools/pack.mjs",
];

fn template() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/extension-template")
}

fn read(file: &str) -> String {
    fs::read_to_string(template().join(file)).unwrap()
}

/// The template's extension, with its test data in place of the internet.
fn runnable() -> Runnable {
    let songs = serde_json::to_string(&read("test/songs.json")).unwrap();
    let script = read("extensions/my-music/index.js");
    Runnable {
        manifest: serde_json::from_str(&read("extensions/my-music/manifest.json")).unwrap(),
        script: format!("globalThis.http = () => ({{ status: 200, body: {songs} }});{script}"),
        settings: Default::default(),
        storage: Storage::new(),
    }
}

#[test]
fn the_example_runs_in_iwaks() {
    let runner = Runner::default();
    let (page, _) = runner.search(runnable(), "cafe", 1).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].title, "Café");

    let (resolved, _) = runner.resolve(runnable(), &page.items[0].id).unwrap();
    let option = &resolved.options[0];
    assert_eq!(option.bit_depth, Some(24));
    let host = option.url.as_ref().unwrap().host_str().unwrap();
    assert!(runnable().manifest.allows_host(host));
    assert_eq!(resolved.tags.track_no, Some(1));
}

/// Needs Node.js, as the frontend does.
#[test]
fn what_its_tool_packs_can_be_installed() {
    let folder = std::env::temp_dir().join(format!("iwaks-template-{}", std::process::id()));
    for file in FILES {
        let to = folder.join(file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(to, read(file)).unwrap();
    }
    let pack = || {
        let mut node = Command::new("node");
        node.arg(folder.join("tools/pack.mjs")).output().unwrap()
    };
    assert!(
        !pack().status.success(),
        "the address is still a placeholder"
    );

    let repo = read("repo.json").replace("YOU/REPO", "me/music");
    fs::write(folder.join("repo.json"), repo).unwrap();
    let output = pack();
    assert!(output.status.success(), "{output:?}");

    let registry = Registry::parse(&fs::read(folder.join("registry.json")).unwrap()).unwrap();
    let entry = &registry.extensions[0];
    let file = entry.url.path_segments().unwrap().next_back().unwrap();
    let package = Package::open(&fs::read(folder.join(file)).unwrap(), entry).unwrap();
    assert_eq!(package.script, read("extensions/my-music/index.js"));

    assert!(pack().status.success(), "packing again changes nothing");
    let script = folder.join("extensions/my-music/index.js");
    fs::write(script, "function search() {}").unwrap();
    let refused = String::from_utf8(pack().stderr).unwrap();
    assert!(refused.contains("Raise the version"), "{refused}");

    fs::remove_dir_all(folder).unwrap();
}
