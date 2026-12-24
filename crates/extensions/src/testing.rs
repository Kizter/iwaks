//! Test helpers: packages, manifests, and a tiny HTTP server on this computer,
//! so no test touches the internet.

use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use url::Url;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::Manifest;

pub(crate) struct Server {
    port: u16,
    hits: Arc<AtomicUsize>,
}

impl Server {
    pub fn url(&self, path: &str) -> Url {
        format!("http://127.0.0.1:{}{path}", self.port)
            .parse()
            .unwrap()
    }

    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

/// `answer` gets the whole request as text and returns the raw response. The
/// connection stays open for a while when the path is `/hold`.
pub(crate) fn serve(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counter.fetch_add(1, Ordering::SeqCst);
            let mut data = Vec::new();
            let mut buffer = [0; 4096];
            let request = loop {
                let n = stream.read(&mut buffer).unwrap_or(0);
                data.extend_from_slice(&buffer[..n]);
                let text = String::from_utf8_lossy(&data).into_owned();
                if n == 0 || is_complete(&text) {
                    break text;
                }
            };
            let _ = stream.write_all(&answer(&request));
            if request.contains(" /hold ") {
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    });
    Server { port, hits }
}

fn is_complete(request: &str) -> bool {
    let Some((head, body)) = request.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, n)| n.trim().parse().unwrap());
    body.len() >= length
}

pub(crate) fn reply(status: &str, headers: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

pub(crate) fn manifest(domains: &[&str], local_network: bool) -> Manifest {
    let json = json!({
        "id": "demo", "name": "Demo", "version": "1.0.0", "apiVersion": 1,
        "domains": domains, "localNetwork": local_network
    });
    Manifest::parse(json.to_string().as_bytes()).unwrap()
}

pub(crate) fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
