//! The HTTP client for everything an extension or a repo points at.
//!
//! The host is checked against the permitted ones on every hop, and the address
//! it resolves to is checked by the resolver itself. The connection then uses
//! exactly those addresses, so a name cannot resolve to a public address for the
//! check and to the user's router a moment later.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use ureq::config::Config;
use ureq::http::{self, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{
    time, Buffers, ConnectionDetails, Connector, DefaultConnector, NextTimeout, Transport,
};
use url::Url;

use crate::{DomainPattern, Manifest};

const MAX_REDIRECTS: usize = 5;
const USER_AGENT: &str = concat!("Iwaks/", env!("CARGO_PKG_VERSION"));
/// Headers that describe the connection; those are Iwaks' own business.
const RESERVED_HEADERS: [&str; 9] = [
    "accept-encoding",
    "connection",
    "content-length",
    "expect",
    "host",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// How long a server may send nothing at all.
const PATIENCE: Duration = Duration::from_secs(30);

/// Why a request was not made or not finished. The messages reach the
/// extension's author through the script, and the user if it does not cope.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum NetError {
    #[error("{0} is not an address Iwaks can open")]
    BadAddress(String),
    #[error("{0} is not in the extension's list of domains")]
    HostNotAllowed(String),
    #[error("{0} is not reachable from here, or is on the local network")]
    AddressNotAllowed(String),
    #[error("the header {0} cannot be used")]
    BadHeader(String),
    #[error("too many redirects")]
    TooManyRedirects,
    #[error("the answer is larger than allowed")]
    TooLarge,
    #[error("the request took too long")]
    TimedOut,
    #[error("the request failed: {0}")]
    Failed(String),
}

/// Where requests may go. Keep one for requests that belong together: it uses
/// a connection again, and opening one can take a second.
#[derive(Debug, Clone)]
pub struct Network {
    /// `None` for repos: any public host, as the user typed the address.
    domains: Option<Vec<DomainPattern>>,
    local: bool,
    agent: ureq::Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Request {
    pub fn get(url: Url) -> Self {
        Self {
            method: Method::Get,
            url,
            headers: Vec::new(),
            body: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// After redirects.
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// An answer whose body is read bit by bit.
pub struct Download {
    pub status: u16,
    headers: http::HeaderMap,
    body: ureq::BodyReader<'static>,
}

impl Download {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// 0 at the end, which may come too early.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, NetError> {
        self.body.read(buffer).map_err(|e| failure(e.into()))
    }
}

impl Network {
    /// Any host on the internet, for fetching registries and packages.
    pub fn public() -> Self {
        Self::new(None, false, PATIENCE)
    }

    /// The hosts an installed extension was allowed.
    pub fn of(manifest: &Manifest) -> Self {
        Self::new(
            Some(manifest.domains.clone()),
            manifest.local_network,
            PATIENCE,
        )
    }

    /// The same hosts, for a server that may be silent for longer than usual.
    pub(crate) fn patient(manifest: &Manifest, patience: Duration) -> Self {
        Self::new(
            Some(manifest.domains.clone()),
            manifest.local_network,
            patience,
        )
    }

    fn new(domains: Option<Vec<DomainPattern>>, local: bool, patience: Duration) -> Self {
        let config = Config::builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .user_agent(USER_AGENT)
            // A proxy would look names up itself, past the resolver below.
            .proxy(None)
            .timeout_resolve(Some(patience))
            .timeout_connect(Some(patience))
            .timeout_send_request(Some(patience))
            .timeout_recv_response(Some(patience))
            .build();
        let connector = Patient {
            inner: DefaultConnector::default(),
            patience,
        };
        let resolver = GuardedResolver {
            local,
            inner: DefaultResolver::default(),
        };
        Self {
            domains,
            local,
            agent: ureq::Agent::with_parts(config, connector, resolver),
        }
    }

    /// Send a request, follow its redirects and read at most `limit` bytes.
    /// Any status is an answer, 404 included.
    pub fn fetch(
        &self,
        request: Request,
        limit: u64,
        deadline: Instant,
    ) -> Result<Response, NetError> {
        check_headers(&request)?;
        let (answer, url) = self.follow(request, Some(deadline))?;
        read(answer, url, limit)
    }

    /// The same for something large: it may take as long as it needs, but the
    /// server may not fall silent for longer than 30 seconds.
    pub fn download(&self, mut request: Request) -> Result<Download, NetError> {
        check_headers(&request)?;
        // Packed bytes could not be counted or continued.
        request
            .headers
            .push(("accept-encoding".into(), "identity".into()));
        let (answer, _) = self.follow(request, None)?;
        let (parts, body) = answer.into_parts();
        Ok(Download {
            status: parts.status.as_u16(),
            headers: parts.headers,
            body: body.into_reader(),
        })
    }

    /// Returns the first answer that is not a redirect, and where it is from.
    fn follow(
        &self,
        mut request: Request,
        deadline: Option<Instant>,
    ) -> Result<(http::Response<ureq::Body>, Url), NetError> {
        for _ in 0..=MAX_REDIRECTS {
            self.check(&request.url)?;
            let answer = self.send(&request, deadline)?;
            let status = answer.status().as_u16();
            let target = answer
                .headers()
                .get("location")
                .filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308))
                .and_then(|l| l.to_str().ok());
            let Some(target) = target else {
                return Ok((answer, request.url));
            };
            let next = request
                .url
                .join(target)
                .map_err(|_| NetError::BadAddress(shorten(target)))?;
            if next.origin() != request.url.origin() {
                // They may hold a token meant for the first host only.
                request.headers.retain(|(name, _)| {
                    let name = name.to_ascii_lowercase();
                    matches!(name.as_str(), "range" | "if-range" | "accept-encoding")
                });
            }
            if !matches!(status, 307 | 308) {
                request.method = Method::Get;
            }
            request.url = next;
        }
        Err(NetError::TooManyRedirects)
    }

    fn check(&self, url: &Url) -> Result<(), NetError> {
        let bad = || NetError::BadAddress(shorten(url.as_str()));
        // Plain http is for the local network; the resolver holds it to that.
        let scheme_ok = url.scheme() == "https" || (self.local && url.scheme() == "http");
        if !scheme_ok || !url.username().is_empty() || url.password().is_some() {
            return Err(bad());
        }
        let host = url.host_str().ok_or_else(bad)?;
        match &self.domains {
            Some(domains) if !domains.iter().any(|d| d.matches(host)) => {
                Err(NetError::HostNotAllowed(host.to_string()))
            }
            _ => Ok(()),
        }
    }

    fn send(
        &self,
        request: &Request,
        deadline: Option<Instant>,
    ) -> Result<http::Response<ureq::Body>, NetError> {
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        if left.is_some_and(|left| left < Duration::from_millis(1)) {
            return Err(NetError::TimedOut);
        }
        let mut builder = http::Request::builder().uri(request.url.as_str());
        for (name, value) in &request.headers {
            let name = http::HeaderName::try_from(name.as_str())
                .map_err(|_| NetError::BadHeader(shorten(name)))?;
            let value = http::HeaderValue::try_from(value.as_str())
                .map_err(|_| NetError::BadHeader(name.to_string()))?;
            builder = builder.header(name, value);
        }
        let bad = |_| NetError::BadAddress(shorten(request.url.as_str()));
        let sent = match request.method {
            Method::Get => {
                let request = builder.method("GET").body(()).map_err(bad)?;
                let request = self.agent.configure_request(request);
                self.agent.run(request.timeout_global(left).build())
            }
            Method::Post => {
                let body = request.body.as_str();
                let request = builder.method("POST").body(body).map_err(bad)?;
                let request = self.agent.configure_request(request);
                self.agent.run(request.timeout_global(left).build())
            }
        };
        sent.map_err(|e| match e {
            ureq::Error::Other(e) if e.is::<Refused>() => {
                NetError::AddressNotAllowed(request.url.host_str().unwrap_or_default().to_string())
            }
            e => failure(e),
        })
    }
}

fn check_headers(request: &Request) -> Result<(), NetError> {
    for (name, _) in &request.headers {
        if RESERVED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            return Err(NetError::BadHeader(name.clone()));
        }
    }
    Ok(())
}

fn read(
    mut answer: http::Response<ureq::Body>,
    url: Url,
    limit: u64,
) -> Result<Response, NetError> {
    let headers = answer
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let mut body = Vec::new();
    // Counted after unpacking gzip, so a small answer cannot grow past it.
    answer
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut body)
        .map_err(|e| failure(e.into()))?;

    if body.len() as u64 > limit {
        return Err(NetError::TooLarge);
    }
    Ok(Response {
        status: answer.status().as_u16(),
        url,
        headers,
        body,
    })
}

fn failure(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::Timeout(_) => NetError::TimedOut,
        e => NetError::Failed(e.to_string()),
    }
}

fn shorten(text: &str) -> String {
    text.chars().take(200).collect()
}

/// Gives up on a server that falls silent. `ureq` itself can only limit the
/// time for a whole body, and nobody knows how long 1.4 GB should take.
#[derive(Debug)]
struct Patient<T> {
    inner: T,
    patience: Duration,
}

impl Connector for Patient<DefaultConnector> {
    type Out = Patient<Box<dyn Transport>>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<()>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let patience = self.patience;
        let transport = self.inner.connect(details, chained)?;
        Ok(transport.map(|inner| Patient { inner, patience }))
    }
}

impl Transport for Patient<Box<dyn Transport>> {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, mut timeout: NextTimeout) -> Result<bool, ureq::Error> {
        if *timeout.after > self.patience {
            timeout.after = time::Duration::Exact(self.patience);
        }
        self.inner.await_input(timeout)
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }

    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

/// Looks a name up and keeps only the addresses that may be connected to.
#[derive(Debug)]
struct GuardedResolver {
    local: bool,
    inner: DefaultResolver,
}

#[derive(Debug, thiserror::Error)]
#[error("address not allowed")]
struct Refused;

impl Resolver for GuardedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let encrypted = uri.scheme_str() == Some("https");
        let found = self.inner.resolve(uri, config, timeout)?;
        let mut allowed = self.empty();
        for address in found.iter() {
            let ok = match reach(address.ip()) {
                Reach::Public => encrypted,
                Reach::Local => self.local,
                Reach::Nowhere => false,
            };
            if ok {
                allowed.push(*address);
            }
        }
        if allowed.is_empty() {
            return Err(ureq::Error::Other(Box::new(Refused)));
        }
        Ok(allowed)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Reach {
    Public,
    /// This computer or the network it is in.
    Local,
    /// Multicast, reserved and documentation ranges.
    Nowhere,
}

fn reach(ip: IpAddr) -> Reach {
    match ip {
        IpAddr::V4(ip) => reach_v4(ip),
        IpAddr::V6(ip) => reach_v6(ip),
    }
}

fn reach_v4(ip: Ipv4Addr) -> Reach {
    let [a, b, c, _] = ip.octets();
    let shared = a == 100 && (64..128).contains(&b); // carrier NAT, Tailscale
    if ip.is_private() || ip.is_loopback() || ip.is_link_local() || shared {
        return Reach::Local;
    }
    let benchmark = a == 198 && (b == 18 || b == 19);
    let protocol = (a, b, c) == (192, 0, 0);
    if a == 0 || a >= 224 || ip.is_documentation() || benchmark || protocol {
        return Reach::Nowhere;
    }
    Reach::Public
}

fn reach_v6(ip: Ipv6Addr) -> Reach {
    let s = ip.segments();
    let embedded = |hi: u16, lo: u16| {
        let ([a, b], [c, d]) = (hi.to_be_bytes(), lo.to_be_bytes());
        reach_v4(Ipv4Addr::new(a, b, c, d))
    };
    // IPv4 addresses in IPv6 clothing: mapped, NAT64 and 6to4.
    if s[..6] == [0, 0, 0, 0, 0, 0xffff] || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return embedded(s[6], s[7]);
    }
    if s[0] == 0x2002 {
        return embedded(s[1], s[2]);
    }
    let unique_local = s[0] & 0xfe00 == 0xfc00;
    let link_local = s[0] & 0xffc0 == 0xfe80;
    if ip.is_loopback() || unique_local || link_local {
        return Reach::Local;
    }
    // Only 2000::/3 is handed out; 2001::/32 is Teredo, 2001:db8::/32 examples.
    let global = s[0] & 0xe000 == 0x2000;
    if !global || (s[0] == 0x2001 && (s[1] == 0 || s[1] == 0xdb8)) {
        return Reach::Nowhere;
    }
    Reach::Public
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{manifest, reply, serve};

    const LIMIT: u64 = 1000;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    /// May reach the test server, but only as `127.0.0.1`.
    fn local() -> Network {
        Network::of(&manifest(&["127.0.0.1"], true))
    }

    fn get(network: &Network, url: &str) -> Result<Response, NetError> {
        network.fetch(Request::get(url.parse().unwrap()), LIMIT, soon())
    }

    #[test]
    fn addresses_are_told_apart() {
        for (ip, expected) in [
            ("1.1.1.1", Reach::Public),
            ("207.241.224.2", Reach::Public),
            ("2606:4700::1111", Reach::Public),
            ("::ffff:1.1.1.1", Reach::Public),
            ("64:ff9b::101:101", Reach::Public),
            ("127.0.0.1", Reach::Local),
            ("10.1.2.3", Reach::Local),
            ("172.16.0.1", Reach::Local),
            ("192.168.1.1", Reach::Local),
            ("169.254.169.254", Reach::Local),
            ("100.100.100.100", Reach::Local),
            ("::1", Reach::Local),
            ("fe80::1", Reach::Local),
            ("fd00::1", Reach::Local),
            ("::ffff:192.168.1.1", Reach::Local),
            ("64:ff9b::c0a8:101", Reach::Local),
            ("2002:c0a8:101::1", Reach::Local),
            ("0.0.0.0", Reach::Nowhere),
            ("224.0.0.1", Reach::Nowhere),
            ("255.255.255.255", Reach::Nowhere),
            ("192.0.2.1", Reach::Nowhere),
            ("::", Reach::Nowhere),
            ("ff02::1", Reach::Nowhere),
            ("::127.0.0.1", Reach::Nowhere),
            ("2001:db8::1", Reach::Nowhere),
            ("2001:0:1::1", Reach::Nowhere),
        ] {
            assert_eq!(reach(ip.parse().unwrap()), expected, "{ip}");
        }
    }

    #[test]
    fn a_permitted_server_answers() {
        let server = serve(|request| {
            assert!(request.contains("x-token: abc"), "{request}");
            assert!(request.contains("user-agent: Iwaks/"), "{request}");
            assert!(request.ends_with("\r\n\r\nhello"), "{request}");
            reply("404 Not Found", "X-Kind: test\r\n", "nothing here")
        });
        let request = Request {
            method: Method::Post,
            url: server.url("/a?b=c"),
            headers: vec![("x-token".into(), "abc".into())],
            body: "hello".into(),
        };
        let response = local().fetch(request, LIMIT, soon()).unwrap();
        assert_eq!(response.status, 404);
        assert_eq!(response.body, b"nothing here");
        assert!(response
            .headers
            .contains(&("x-kind".to_string(), "test".to_string())));
    }

    #[test]
    fn the_local_network_is_closed_without_permission() {
        let server = serve(|_| reply("200 OK", "", "secret"));
        let port = server.url("/").port().unwrap();
        for network in [
            Network::public(),
            Network::of(&manifest(&["*.example.org"], false)),
        ] {
            // Plain http is refused before any lookup.
            assert!(matches!(
                get(&network, server.url("/").as_str()),
                Err(NetError::BadAddress(_))
            ));
        }
        for host in ["127.0.0.1", "localhost", "[::1]", "2130706433"] {
            let url = format!("https://{host}:{port}/");
            assert!(
                matches!(
                    get(&Network::public(), &url),
                    Err(NetError::AddressNotAllowed(_))
                ),
                "{url}"
            );
        }
        assert_eq!(server.hits(), 0, "nothing may have been sent");
    }

    #[test]
    fn plain_http_stays_on_the_local_network() {
        let network = Network::of(&manifest(&["1.1.1.1"], true));
        assert_eq!(
            get(&network, "http://1.1.1.1/"),
            Err(NetError::AddressNotAllowed("1.1.1.1".into()))
        );
    }

    #[test]
    fn every_redirect_is_checked() {
        let other = serve(|_| reply("200 OK", "", "should not be reached"));
        let elsewhere = other.url("/").as_str().replace("127.0.0.1", "localhost");
        let server = serve(move |request| {
            let to = |target: &str| reply("302 Found", &format!("Location: {target}\r\n"), "");
            match request.split(' ').nth(1).unwrap() {
                "/ok" => to("/end"),
                "/end" => reply("200 OK", "", "done"),
                "/loop" => to("/loop"),
                "/file" => to("file:///C:/Windows/win.ini"),
                _ => to(&elsewhere),
            }
        });
        let get = |path: &str| get(&local(), server.url(path).as_str());

        let end = get("/ok").unwrap();
        assert_eq!(
            (end.body.as_slice(), end.url.path()),
            (&b"done"[..], "/end")
        );
        assert_eq!(get("/loop"), Err(NetError::TooManyRedirects));
        assert!(matches!(get("/file"), Err(NetError::BadAddress(_))));
        assert_eq!(
            get("/other"),
            Err(NetError::HostNotAllowed("localhost".into()))
        );
        assert_eq!(other.hits(), 0);
    }

    #[test]
    fn a_token_is_not_carried_to_another_server() {
        let second = serve(|request| reply("200 OK", "", request));
        let target = second.url("/").to_string();
        let first = serve(move |_| reply("302 Found", &format!("Location: {target}\r\n"), ""));
        let mut request = Request::get(first.url("/"));
        request
            .headers
            .push(("Authorization".into(), "secret".into()));
        request.headers.push(("Range".into(), "bytes=5-".into()));
        let response = local().fetch(request, LIMIT, soon()).unwrap();
        let seen = String::from_utf8(response.body).unwrap();
        assert!(seen.starts_with("GET / HTTP/1.1"), "{seen}");
        assert!(!seen.contains("secret"), "{seen}");
        assert!(seen.contains("range: bytes=5-"), "{seen}");
    }

    #[test]
    fn a_connection_is_used_again() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        // Accepts a single connection, so a second one would get no answer.
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            while stream.read(&mut buffer).is_ok_and(|n| n > 0) {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        });
        let network = local();
        for _ in 0..3 {
            assert_eq!(get(&network, &url).unwrap().body, b"ok");
        }
    }

    #[test]
    fn size_and_time_are_limited() {
        let big = serve(|_| reply("200 OK", "", &"x".repeat(LIMIT as usize + 1)));
        assert_eq!(
            get(&local(), big.url("/").as_str()),
            Err(NetError::TooLarge)
        );

        // Sends its headers, then keeps the client waiting for the body.
        let slow = serve(|_| b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc".to_vec());
        let start = Instant::now();
        let result = local().fetch(
            Request::get(slow.url("/hold")),
            LIMIT,
            start + Duration::from_millis(400),
        );
        assert_eq!(result, Err(NetError::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_download_may_be_slow_but_not_silent() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\n");
            // Slower in total than the client's patience, but never for long.
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(100));
                let _ = stream.write_all(b"x");
            }
            std::thread::sleep(Duration::from_secs(5));
        });
        let domains = manifest(&["127.0.0.1"], true).domains;
        let network = Network::new(Some(domains), true, Duration::from_millis(500));
        let mut answer = network
            .download(Request::get(url.parse().unwrap()))
            .unwrap();
        assert_eq!(answer.header("Content-Length"), Some("99"));
        let start = Instant::now();
        let mut received = 0;
        let end = loop {
            match answer.read(&mut [0; 10]) {
                Ok(n) => received += n,
                Err(e) => break e,
            }
        };
        assert_eq!((received, end), (8, NetError::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    #[ignore = "contacts example.org"]
    fn live_https() {
        let page = get(&Network::public(), "https://example.org/").map(|r| r.status);
        assert!(
            matches!(page, Ok(200) | Err(NetError::TooLarge)),
            "{page:?}"
        );
    }

    #[test]
    fn headers_cannot_break_out() {
        for (name, value) in [
            ("Host", "evil"),
            ("content-length", "0"),
            ("a b", "x"),
            ("x", "a\r\nHost: evil"),
        ] {
            let mut request = Request::get("https://example.org/".parse().unwrap());
            request.headers.push((name.into(), value.into()));
            let result = Network::public().fetch(request, LIMIT, soon());
            assert!(matches!(result, Err(NetError::BadHeader(_))), "{name}");
        }
    }
}
