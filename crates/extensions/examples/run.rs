//! Try an extension from its source folder, in the same sandbox Iwaks uses.
//!
//! `cargo run -p iwaks-extensions --example run -- <folder> search <query> [page]`
//! `cargo run -p iwaks-extensions --example run -- <folder> browse [<kind> <id>]`
//! `cargo run -p iwaks-extensions --example run -- <folder> resolve <id>`
//! `cargo run -p iwaks-extensions --example run -- <folder> download <id> <quality>`
//! `cargo run -p iwaks-extensions --example run -- <folder> verify`
//!
//! This contacts the real service. After `resolve`, the first bytes of every
//! option and of the cover are fetched, to see that they are allowed and there.
//! `download` lets the extension save the song into a fresh folder and reports
//! the file, its size, and its first bytes. `verify` opens the browser for an
//! extension with a signed session.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iwaks_extensions::net::{Method, Network, Request};
use iwaks_extensions::runner::Runner;
use iwaks_extensions::sandbox::{Action, Limits, Received, Sandbox, Storage};
use iwaks_extensions::store::Runnable;
use iwaks_extensions::Manifest;
use serde_json::{json, Value};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let [folder, "download", id, quality] = args.as_slice() {
        return download(Path::new(folder), id, quality);
    }
    if let [folder, "verify"] = args.as_slice() {
        let manifest = Manifest::from_package(&fs::read(Path::new(folder).join("manifest.json"))?)?;
        return Ok(Runner::verify(&manifest)?);
    }
    let (folder, action, input) = match args.as_slice() {
        [folder, "search", query] => (folder, Action::Search, json!({"query": query, "page": 1})),
        [folder, "search", query, page] => {
            let page: u32 = page.parse()?;
            (
                folder,
                Action::Search,
                json!({"query": query, "page": page}),
            )
        }
        [folder, "browse"] => (folder, Action::Browse, json!({})),
        [folder, "browse", kind, id] => (folder, Action::Browse, json!({ "kind": kind, "id": id })),
        [folder, "resolve", id] => (folder, Action::Resolve, json!({ "id": id })),
        _ => {
            return Err("usage: run <folder> search <query> [page] | browse [<kind> <id>] | resolve <id> | download <id> <quality> | verify".into());
        }
    };
    let folder = Path::new(folder);
    let mut manifest = Manifest::from_package(&fs::read(folder.join("manifest.json"))?)?;
    let settings = manifest.default_settings();
    manifest.allow_entered_hosts(&settings);
    let script = fs::read_to_string(folder.join("index.js"))?;
    let network = Network::of(&manifest);

    let start = Instant::now();
    let sandbox = Sandbox::new(manifest, &script, Limits::default());
    let answer = sandbox
        .call(action, &input, &settings, Storage::new())?
        .value;
    println!("{}", serde_json::to_string_pretty(&answer)?);
    eprintln!("took {:.1} s", start.elapsed().as_secs_f32());

    let options = answer["options"].as_array().into_iter().flatten();
    let urls = options.map(|o| &o["url"]).chain([&answer["coverUrl"]]);
    for url in urls.filter_map(Value::as_str) {
        let request = Request {
            method: Method::Get,
            url: url.parse()?,
            headers: vec![("Range".into(), "bytes=0-15".into())],
            body: String::new(),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        match network.fetch(request, 16, deadline) {
            Ok(r) => eprintln!("{} {} from {}", r.status, r.body.escape_ascii(), r.url),
            Err(e) => eprintln!("FAILED {url}: {e}"),
        }
    }
    Ok(())
}

fn download(folder: &Path, id: &str, quality: &str) -> Result<()> {
    let mut manifest = Manifest::from_package(&fs::read(folder.join("manifest.json"))?)?;
    let settings = manifest.default_settings();
    manifest.allow_entered_hosts(&settings);
    let script = fs::read_to_string(folder.join("index.js"))?;
    let extension = Runnable {
        settings,
        manifest,
        script,
        storage: Storage::new(),
    };
    let workspace = std::env::temp_dir().join(format!("iwaks-example-{}", std::process::id()));
    let _ = fs::remove_dir_all(&workspace);
    fs::create_dir_all(&workspace)?;
    let start = Instant::now();
    let steps = Mutex::new((0, 0));
    let report = Arc::new(move |got: Received| {
        let share = match got.total {
            Some(total) => got.bytes * 100 / total.max(1),
            None => got.percent.unwrap_or(0).into(),
        };
        let mut steps = steps.lock().unwrap();
        if share / 25 != steps.0 || steps.1 == 0 {
            *steps = (share / 25, 1);
            println!("{share}% ({} of {:?} bytes)", got.bytes, got.total);
        }
    });
    let (saved, _) =
        Runner::default().download(extension, id, quality, &workspace, Arc::default(), report)?;
    let bytes = fs::read(&saved)?;
    let head = &bytes[..bytes.len().min(16)];
    println!(
        "saved {} ({} bytes) in {:.1} s, starts {:02x?}",
        saved.display(),
        bytes.len(),
        start.elapsed().as_secs_f32(),
        head
    );
    match iwaks_tags::read::read_unnamed(&saved) {
        Ok((meta, extension)) => println!(
            "library reads it as .{extension}, {:.1} s, {} Hz",
            meta.duration_ms as f64 / 1000.0,
            meta.sample_rate.unwrap_or(0)
        ),
        Err(e) => println!("the library cannot read it: {e}"),
    }
    Ok(())
}
