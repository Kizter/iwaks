//! Runs an extension's script in QuickJS.
//!
//! Every call gets an engine of its own, so nothing leaks from one call to the
//! next except what the extension puts in `storage`. The script can reach only
//! the functions defined in `prelude.js`: no files, no processes, no timers.
//!
//! The engine is stopped when its time is up, but it can only stop between
//! steps. A built-in function on a large text can run far longer, and a thread
//! cannot be killed safely. So the caller stops waiting at the deadline, and the
//! extension stays refused until that thread has ended.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rquickjs::context::EvalOptions;
use rquickjs::{qjs, Context, Ctx, Exception, Function, Object, Runtime, Value};
use serde::Deserialize;
use serde_json::{json, Map};

use crate::net::{Method, Network, Request};
use crate::Manifest;

const PRELUDE: &str = include_str!("prelude.js");
/// Mornye's functions, for the extensions made for it.
const MORNYE: &str = include_str!("mornye.js");
const MAX_HTTP_BYTES: u64 = 10 * 1024 * 1024;
const MAX_STORAGE_BYTES: usize = 1024 * 1024;
/// Largest result of one call, as JSON.
const MAX_RESULT_BYTES: usize = 2 * 1024 * 1024;
const MAX_LOG_LINES: u32 = 50;
const MAX_MESSAGE_CHARS: usize = 300;
/// What the engine may use of its thread's stack; the rest is for Rust.
const SCRIPT_STACK: usize = 512 * 1024;
const THREAD_STACK: usize = 4 * 1024 * 1024;
/// Time for the engine to notice the deadline by itself.
const GRACE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub time: Duration,
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            time: Duration::from_secs(30),
            memory: 64 * 1024 * 1024,
        }
    }
}

/// What an extension can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Search,
    /// Suggestions, or what is inside one. Extensions may leave it out.
    Browse,
    Resolve,
    Download,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Action::Search => "search",
            Action::Browse => "browse",
            Action::Resolve => "resolve",
            Action::Download => "download",
        }
    }
}

/// How much of a file an extension has downloaded so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Received {
    pub bytes: u64,
    pub total: Option<u64>,
    /// For a file in many pieces, whose size nobody says.
    pub percent: Option<u8>,
}

pub type Report = Arc<dyn Fn(Received) + Send + Sync>;

/// What a download needs and search does not: a folder of its own, a way to
/// stop it and to follow it, and more time than a search takes.
#[derive(Clone, Default)]
pub struct CallOptions {
    pub workspace: Option<PathBuf>,
    pub cancel: Option<Arc<AtomicBool>>,
    pub time: Option<Duration>,
    pub report: Option<Report>,
}

pub type Storage = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// Whatever the function returned; its shape has not been checked.
    pub value: serde_json::Value,
    /// To be saved. A failed call returns none, so it changes nothing.
    pub storage: Storage,
}

#[derive(Debug, Clone, thiserror::Error, PartialEq, Eq)]
pub enum CallError {
    #[error("The extension took too long to answer.")]
    TimedOut,
    #[error("The extension has no {0} function.")]
    MissingFunction(&'static str),
    #[error("The extension never finished its answer.")]
    NeverFinished,
    #[error("The extension's answer is too large.")]
    TooLarge,
    #[error("The extension reported a problem: {0}")]
    Script(String),
    #[error("The extension's answer is not what Iwaks expects.")]
    NotUnderstood,
    #[error("The extension needs you to verify in your browser first.")]
    NeedsVerification,
    #[error("The extension could not be run.")]
    Broken,
}

/// One installed extension, ready to be called.
pub struct Sandbox {
    manifest: Arc<Manifest>,
    script: Arc<str>,
    limits: Limits,
    /// Calls that did not stop in time.
    stuck: Mutex<Vec<JoinHandle<()>>>,
}

impl Sandbox {
    pub fn new(manifest: Manifest, script: &str, limits: Limits) -> Self {
        Self {
            manifest: Arc::new(manifest),
            script: script.into(),
            limits,
            stuck: Mutex::default(),
        }
    }

    /// Whether it was made for exactly this extension, permissions included.
    pub fn runs(&self, manifest: &Manifest, script: &str) -> bool {
        *self.manifest == *manifest && *self.script == *script
    }

    /// Call `search` or `resolve`. Blocks for at most about [`Limits::time`].
    pub fn call(
        &self,
        action: Action,
        args: &serde_json::Value,
        settings: &Map<String, serde_json::Value>,
        storage: Storage,
    ) -> Result<Output, CallError> {
        self.call_with(action, args, settings, storage, CallOptions::default())
    }

    /// The same with a folder and a stop button for a download.
    pub fn call_with(
        &self,
        action: Action,
        args: &serde_json::Value,
        settings: &Map<String, serde_json::Value>,
        storage: Storage,
        options: CallOptions,
    ) -> Result<Output, CallError> {
        let stuck = {
            let mut all = self.stuck();
            all.retain(|thread| !thread.is_finished());
            !all.is_empty()
        };
        if stuck {
            return Err(CallError::TimedOut);
        }
        let time = options.time.unwrap_or(self.limits.time);
        let deadline = Instant::now() + time;
        let unverified = Arc::new(AtomicBool::new(false));
        let call = Call {
            manifest: Arc::clone(&self.manifest),
            script: Arc::clone(&self.script),
            memory: self.limits.memory,
            deadline,
            action,
            args: args.to_string(),
            settings: json!(settings).to_string(),
            options,
            unverified: Arc::clone(&unverified),
        };
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(format!("extension-{}", self.manifest.id))
            .stack_size(THREAD_STACK)
            .spawn(move || {
                let _ = tx.send(call.run(storage));
            })
            .map_err(|_| CallError::Broken)?;
        match rx.recv_timeout(time + GRACE) {
            // Extensions have many words for this one.
            Ok(Err(CallError::Script(why))) if unverified.load(Ordering::Relaxed) => {
                iwaks_log::line(
                    iwaks_log::Level::Info,
                    &format!("extension {} needs verification: {why}", self.manifest.id),
                );
                Err(CallError::NeedsVerification)
            }
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.stuck().push(thread);
                Err(CallError::TimedOut)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CallError::Broken),
        }
    }

    fn stuck(&self) -> std::sync::MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.stuck.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Everything one call needs, moved to its thread.
struct Call {
    manifest: Arc<Manifest>,
    script: Arc<str>,
    memory: usize,
    deadline: Instant,
    action: Action,
    args: String,
    settings: String,
    options: CallOptions,
    /// Set when a request was not sent because the user has to verify first.
    unverified: Arc<AtomicBool>,
}

type Outcome = Rc<RefCell<Option<Result<String, String>>>>;

impl Call {
    fn run(self, storage: Storage) -> Result<Output, CallError> {
        let runtime = Runtime::new().map_err(|_| CallError::Broken)?;
        runtime.set_memory_limit(self.memory);
        runtime.set_max_stack_size(SCRIPT_STACK);
        let deadline = self.deadline;
        let cancel = self.options.cancel.clone().unwrap_or_default();
        // A cancelled call ends like a late one; whoever cancelled it knows why.
        let is_late = move || cancel.load(Ordering::Relaxed) || Instant::now() >= deadline;
        runtime.set_interrupt_handler(Some(Box::new(is_late.clone())));
        let context = Context::full(&runtime).map_err(|_| CallError::Broken)?;

        let storage = Rc::new(RefCell::new(storage));
        let outcome = Outcome::default();
        let started = context.with(|ctx| {
            self.start(&ctx, &storage, &outcome).map_err(|e| match e {
                Stopped::Because(e) => e,
                Stopped::Thrown => CallError::Script(exception(&ctx)),
            })
        });
        // Being late explains whatever else went wrong.
        if is_late() {
            return Err(CallError::TimedOut);
        }
        started?;

        let result = loop {
            if let Some(result) = outcome.borrow_mut().take() {
                break result;
            }
            if is_late() {
                return Err(CallError::TimedOut);
            }
            if !context.with(|ctx| run_one_job(&ctx)) {
                return Err(CallError::NeverFinished);
            }
        };
        let text = result.map_err(|message| {
            if is_late() {
                CallError::TimedOut
            } else {
                CallError::Script(shorten(&message))
            }
        })?;
        if text.len() > MAX_RESULT_BYTES {
            return Err(CallError::TooLarge);
        }
        let value = serde_json::from_str(&text)
            .map_err(|_| CallError::Script("its answer cannot be read".into()))?;
        let storage = storage.borrow().clone();
        Ok(Output { value, storage })
    }

    /// Load the script and call the function; the answer comes in `outcome`.
    fn start(
        &self,
        ctx: &Ctx<'_>,
        storage: &Rc<RefCell<Storage>>,
        outcome: &Outcome,
    ) -> Result<(), Stopped> {
        let native = self.native(ctx, storage, outcome)?;
        let prelude: Function = ctx.eval(PRELUDE)?;
        let run: Function = prelude.call((native.clone(), self.settings.as_str()))?;
        let name = self.action.name();
        if let Some(mornye) = &self.manifest.mornye {
            crate::mornye::add_native(
                ctx,
                &native,
                self.deadline,
                &self.manifest,
                self.options.clone(),
                Arc::clone(&self.unverified),
            )?;
            let setup: Function = ctx.eval(MORNYE)?;
            let options = json!(mornye).to_string();
            let adapt: Function = setup.call((native, options, self.settings.as_str()))?;
            // Mornye does not run scripts in strict mode.
            let mut options = EvalOptions::default();
            options.strict = false;
            let _: Value = ctx.eval_with_options(&*self.script, options)?;
            let target: Function = adapt.call((name,))?;
            run.call::<_, ()>((target, self.args.as_str()))?;
            return Ok(());
        }
        let _: Value = ctx.eval(&*self.script)?;
        // `typeof` also finds functions declared with `const`.
        let target: Value = ctx.eval(format!("typeof {name} == 'function' ? {name} : null"))?;
        if target.is_null() {
            return Err(Stopped::Because(CallError::MissingFunction(name)));
        }
        run.call::<_, ()>((target, self.args.as_str()))?;
        Ok(())
    }

    /// The Rust side of the functions in `prelude.js`.
    fn native<'js>(
        &self,
        ctx: &Ctx<'js>,
        storage: &Rc<RefCell<Storage>>,
        outcome: &Outcome,
    ) -> rquickjs::Result<Object<'js>> {
        let native = Object::new(ctx.clone())?;

        let network = Network::of(&self.manifest);
        let deadline = self.deadline;
        native.set(
            "http",
            Function::new(ctx.clone(), move |ctx: Ctx<'_>, request: String| {
                http(&network, &request, deadline).map_err(|e| Exception::throw_message(&ctx, &e))
            })?,
        )?;

        let id = self.manifest.id.clone();
        let lines = Cell::new(0);
        native.set(
            "log",
            Function::new(ctx.clone(), move |message: String| {
                if lines.replace(lines.get() + 1) < MAX_LOG_LINES {
                    iwaks_log::line(
                        iwaks_log::Level::Info,
                        &format!("extension {id}: {}", shorten(&message)),
                    );
                }
            })?,
        )?;

        let store = Rc::clone(storage);
        native.set(
            "get",
            Function::new(ctx.clone(), move |key: String| {
                store.borrow().get(&key).cloned()
            })?,
        )?;
        let store = Rc::clone(storage);
        native.set(
            "set",
            Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, key: String, value: String| {
                    put(&mut store.borrow_mut(), key, value)
                        .map_err(|e| Exception::throw_message(&ctx, e))
                },
            )?,
        )?;
        let store = Rc::clone(storage);
        native.set(
            "remove",
            Function::new(ctx.clone(), move |key: String| {
                store.borrow_mut().remove(&key);
            })?,
        )?;

        for (name, failed) in [("done", false), ("fail", true)] {
            let outcome = Rc::clone(outcome);
            native.set(
                name,
                Function::new(ctx.clone(), move |text: String| {
                    let result = if failed { Err(text) } else { Ok(text) };
                    outcome.borrow_mut().get_or_insert(result);
                })?,
            )?;
        }
        Ok(native)
    }
}

/// Run the next promise callback; `false` when none is waiting.
///
/// `Ctx::drain_jobs` would run all of them, which an extension can make endless.
fn run_one_job(ctx: &Ctx<'_>) -> bool {
    let mut job_ctx = std::ptr::null_mut();
    // SAFETY: `ctx` proves the runtime is alive and locked by this thread, and
    // QuickJS only writes a borrowed pointer to `job_ctx`.
    let ran = unsafe {
        let runtime = qjs::JS_GetRuntime(ctx.as_raw().as_ptr());
        qjs::JS_ExecutePendingJob(runtime, &mut job_ctx)
    };
    if ran < 0 {
        // It belongs to that job alone; the extension's promise says the rest.
        ctx.catch();
    }
    ran != 0
}

enum Stopped {
    Because(CallError),
    /// The reason is the exception waiting in the engine.
    Thrown,
}

impl From<rquickjs::Error> for Stopped {
    fn from(_: rquickjs::Error) -> Self {
        Self::Thrown
    }
}

/// The waiting exception as one line.
fn exception(ctx: &Ctx<'_>) -> String {
    let thrown = ctx.catch();
    let message = match thrown.as_exception() {
        Some(e) => e.message(),
        None => thrown.as_string().and_then(|s| s.to_string().ok()),
    };
    shorten(&message.unwrap_or_else(|| "unknown error".into()))
}

fn shorten(text: &str) -> String {
    text.chars().take(MAX_MESSAGE_CHARS).collect()
}

fn put(storage: &mut Storage, key: String, value: String) -> Result<(), &'static str> {
    let others: usize = storage
        .iter()
        .filter(|(k, _)| **k != key)
        .map(|(k, v)| k.len() + v.len())
        .sum();
    if others + key.len() + value.len() > MAX_STORAGE_BYTES {
        return Err("storage is full");
    }
    storage.insert(key, value);
    Ok(())
}

/// Returns `[JSON of status, url and headers, body]`.
fn http(network: &Network, request: &str, deadline: Instant) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Wanted {
        url: String,
        method: String,
        headers: Vec<(String, String)>,
        body: String,
    }
    let wanted: Wanted = serde_json::from_str(request).map_err(|e| e.to_string())?;
    let request = Request {
        method: match wanted.method.as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            _ => return Err("http can only GET and POST".into()),
        },
        url: wanted
            .url
            .parse()
            .map_err(|_| "http needs a complete address".to_string())?,
        headers: wanted.headers,
        body: wanted.body,
    };
    let response = network
        .fetch(request, MAX_HTTP_BYTES, deadline)
        .map_err(|e| e.to_string())?;
    let mut headers = BTreeMap::<String, String>::new();
    for (name, value) in response.headers {
        headers
            .entry(name)
            .and_modify(|all| *all = format!("{all}, {value}"))
            .or_insert(value);
    }
    let meta = json!({ "status": response.status, "url": response.url, "headers": headers });
    let body = String::from_utf8_lossy(&response.body).into_owned();
    Ok(vec![meta.to_string(), body])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{manifest, reply, serve};

    const QUICK: Limits = Limits {
        time: Duration::from_millis(500),
        memory: 64 * 1024 * 1024,
    };

    fn sandbox(script: &str, limits: Limits) -> Sandbox {
        Sandbox::new(manifest(&["127.0.0.1"], true), script, limits)
    }

    fn search(sandbox: &Sandbox, storage: Storage) -> Result<Output, CallError> {
        let settings = json!({ "server": "home" });
        sandbox.call(
            Action::Search,
            &json!({ "query": "a", "page": 1 }),
            settings.as_object().unwrap(),
            storage,
        )
    }

    /// The result of a `search` with this body.
    fn run(body: &str) -> Result<serde_json::Value, CallError> {
        let script = format!("async function search({{ query, page }}) {{ {body} }}");
        search(&sandbox(&script, Limits::default()), Storage::new()).map(|o| o.value)
    }

    fn message(result: Result<serde_json::Value, CallError>) -> String {
        match result {
            Err(CallError::Script(message)) => message,
            other => panic!("expected a script error, got {other:?}"),
        }
    }

    #[test]
    fn calls_a_function_in_any_style() {
        for script in [
            "function search({ query, page }) { return { items: [query, page] } }",
            "async function search({ query, page }) { await null; return { items: [query, page] } }",
            "const search = ({ query, page }) => ({ items: [query, page] })",
        ] {
            let output = search(&sandbox(script, Limits::default()), Storage::new()).unwrap();
            assert_eq!(output.value, json!({ "items": ["a", 1] }), "{script}");
        }
        assert_eq!(run("return settings.server"), Ok(json!("home")));
        assert_eq!(run(""), Ok(json!(null)));
    }

    #[test]
    fn mistakes_are_reported() {
        assert_eq!(message(run("throw new Error('no luck')")), "no luck");
        assert_eq!(message(run("throw 'text'")), "text");
        assert_eq!(
            message(run("throw { toString() { throw 1 } }")),
            "unknown error"
        );
        assert_eq!(
            message(run("throw 'x'.repeat(1e6)")).len(),
            MAX_MESSAGE_CHARS
        );
        assert!(message(run("missing()")).contains("missing"));
        assert_eq!(
            run("await new Promise(() => {})"),
            Err(CallError::NeverFinished)
        );
        assert_eq!(run("return 'x'.repeat(3e6)"), Err(CallError::TooLarge));

        let load = |script| search(&sandbox(script, Limits::default()), Storage::new());
        assert!(matches!(load("function ("), Err(CallError::Script(_))));
        assert_eq!(
            load("let search = 1"),
            Err(CallError::MissingFunction("search"))
        );
    }

    #[test]
    fn there_is_nothing_else_to_reach() {
        for name in [
            "require",
            "process",
            "std",
            "os",
            "fetch",
            "XMLHttpRequest",
            "WebSocket",
            "Worker",
            "setTimeout",
            "window",
            "native",
        ] {
            assert_eq!(
                run(&format!("return typeof {name}")),
                Ok(json!("undefined"))
            );
        }
        for import in ["import('std')", "import('./index.js')", "import('C:/x.js')"] {
            assert!(run(&format!("await {import}")).is_err(), "{import}");
        }
    }

    #[test]
    fn scripts_without_end_are_stopped() {
        for body in [
            "while (true) {}",
            "for (;;) { try { while (true) {} } catch {} finally { continue } }",
            "while (true) await null",
            "const f = () => { Promise.resolve().then(f) }; f(); await new Promise(() => {})",
            "/(a+)+$/.test('a'.repeat(60) + 'b')",
            "return { toJSON() { while (true) {} } }",
        ] {
            let sandbox = sandbox(&format!("async function search() {{ {body} }}"), QUICK);
            let start = Instant::now();
            assert_eq!(
                search(&sandbox, Storage::new()),
                Err(CallError::TimedOut),
                "{body}"
            );
            assert!(start.elapsed() < QUICK.time + GRACE, "{body}");
            assert!(
                sandbox.stuck().is_empty(),
                "{body}: the engine must stop it"
            );
        }
        let while_loading = sandbox("while (true) {}", QUICK);
        assert_eq!(
            search(&while_loading, Storage::new()),
            Err(CallError::TimedOut)
        );
    }

    #[test]
    fn a_call_the_engine_cannot_stop_is_left_behind() {
        // One built-in call that takes seconds and never looks at the clock.
        let script = "function search() { 'a'.repeat(2e6).indexOf('a'.repeat(1e6) + 'b') }";
        let sandbox = sandbox(script, QUICK);
        let start = Instant::now();
        assert_eq!(search(&sandbox, Storage::new()), Err(CallError::TimedOut));
        assert!(start.elapsed() < QUICK.time + GRACE * 2);
        assert!(sandbox.stuck().len() == 1);

        let again = Instant::now();
        assert_eq!(search(&sandbox, Storage::new()), Err(CallError::TimedOut));
        assert!(
            again.elapsed() < Duration::from_millis(100),
            "no second thread may join the first"
        );
    }

    #[test]
    fn memory_and_recursion_are_limited() {
        for body in [
            "const a = []; while (true) a.push(new Array(1000).fill(1.5))",
            "const a = []; while (true) { a.push('x'.repeat(1e5) + a.length); await null }",
            "const a = []; while (true) a.push(new Uint8Array(1e6))",
            "return new ArrayBuffer(1e9)",
            "const f = () => f() + 1; f()",
            "let a = []; for (let i = 0; i < 1e6; i++) a = [a]; return a",
        ] {
            let result = run(body);
            assert!(
                matches!(result, Err(CallError::Script(_) | CallError::NeverFinished)),
                "{body}: {result:?}"
            );
        }
        // The next call starts clean.
        assert_eq!(run("return 1"), Ok(json!(1)));
    }

    #[test]
    fn storage_survives_only_a_successful_call() {
        let script = "function search() {
            const n = Number(storage.get('n')) + 1;
            storage.set('n', n);
            storage.remove('old');
            if (n > 2) throw new Error('stop');
            return [n, storage.get('nothing')];
        }";
        let sandbox = sandbox(script, Limits::default());
        let old = Storage::from([("old".into(), "x".into())]);
        let first = search(&sandbox, old).unwrap();
        assert_eq!(first.value, json!([1, null]));
        assert_eq!(first.storage, Storage::from([("n".into(), "1".into())]));
        let second = search(&sandbox, first.storage).unwrap();
        assert_eq!(second.value[0], 2);
        assert!(search(&sandbox, second.storage).is_err());

        assert_eq!(
            message(run(
                "storage.set('a', 'x'.repeat(6e5)); storage.set('b', 'x'.repeat(6e5))"
            )),
            "storage is full"
        );
        // Replacing a value does not count it twice.
        assert_eq!(
            run("for (let i = 0; i < 5; i++) storage.set('a', 'x'.repeat(6e5))"),
            Ok(json!(null))
        );
    }

    #[test]
    fn http_works_and_stays_inside_the_permission() {
        let server = serve(|request| {
            assert!(request.contains("x-a: 1"), "{request}");
            reply(
                "200 OK",
                "Set-Cookie: a\r\nSet-Cookie: b\r\n",
                r#"{"ok":"yes"}"#,
            )
        });
        let url = server.url("/");
        assert_eq!(
            run(&format!(
                "const r = await http('{url}', {{ method: 'post', headers: {{ 'x-a': 1 }}, body: 'b' }});
                 return [r.status, r.url, r.headers['set-cookie'], JSON.parse(r.body).ok]"
            )),
            Ok(json!([200, url, "a, b", "yes"]))
        );
        let refused = message(run("http('https://example.org/')"));
        assert!(refused.contains("example.org is not in"), "{refused}");
        assert_eq!(
            run("try { http('https://example.org/') } catch (e) { return 'caught' }"),
            Ok(json!("caught"))
        );
        assert!(message(run("http('file:///C:/Windows/win.ini')")).contains("not an address"));
        assert!(message(run("http('/relative')")).contains("complete address"));
        assert!(message(run("http('https://a.org', { method: 'PUT' })")).contains("GET and POST"));
    }

    #[test]
    fn a_silent_server_counts_against_the_time() {
        let server = serve(|_| Vec::new());
        let script = format!("function search() {{ http('{}') }}", server.url("/hold"));
        let sandbox = sandbox(&script, QUICK);
        assert_eq!(search(&sandbox, Storage::new()), Err(CallError::TimedOut));
        assert!(sandbox.stuck().is_empty());
    }
}
