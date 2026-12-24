//! Try an extension from its source folder, in the same sandbox Iwaks uses.
//!
//! `cargo run -p iwaks-extensions --example run -- <folder> search <query> [page]`
//! `cargo run -p iwaks-extensions --example run -- <folder> resolve <id>`
//!
//! This contacts the real service. After `resolve`, the first bytes of every
//! option and of the cover are fetched, to see that they are allowed and there.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use iwaks_extensions::net::{Method, Network, Request};
use iwaks_extensions::sandbox::{Action, Limits, Sandbox, Storage};
use iwaks_extensions::Manifest;
use serde_json::{json, Map, Value};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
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
        [folder, "resolve", id] => (folder, Action::Resolve, json!({ "id": id })),
        _ => return Err("usage: run <folder> search <query> [page] | resolve <id>".into()),
    };
    let folder = Path::new(folder);
    let manifest: Manifest = serde_json::from_slice(&fs::read(folder.join("manifest.json"))?)?;
    let script = fs::read_to_string(folder.join("index.js"))?;
    let network = Network::of(&manifest);

    let start = Instant::now();
    let sandbox = Sandbox::new(manifest, &script, Limits::default());
    let answer = sandbox
        .call(action, &input, &Map::new(), Storage::new())?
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
