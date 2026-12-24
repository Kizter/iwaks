---
title: "QuickJS sandbox and guarded HTTP client"
labels: ["enhancement", "priority:P1", "area:extensions", "area:security"]
milestone: "v1.3.0"
status: "done"
---

## Summary

Runs an extension's code without letting it touch the computer
(`docs/design-v1.3.0.md` §5.3, §5.4). Still not called by the app.

## Spike

QuickJS-ng (`rquickjs` 0.15) builds with MSVC and needs no extra tools. Endless
loops, runaway regular expressions, recursion and memory use are all stopped.
**One case is not**: a single built-in call on a large text, such as `indexOf`,
never looks at the clock. That shaped the sandbox below.

## Outcome

- **Sandbox** (`sandbox.rs`): each call gets a new engine on its own thread, with
  30 s and 64 MB. If the engine does not stop itself, the caller stops waiting
  half a second later and the extension is refused until that thread ends.
- **What a script can use** (`prelude.js`): `http`, `settings`, `storage` (1 MB)
  and `log`, besides plain JavaScript. No files, processes, modules or timers.
  `storage` is kept only when the call succeeds.
- **HTTP client** (`net.rs`): the host is checked on every redirect, and the
  resolver drops addresses that are not allowed. The connection uses those same
  addresses, so DNS cannot change its answer in between. Headers set by the
  extension are not carried to another server. Answers stop at 10 MB, unpacked.
- Plain `http://` works only for local addresses, with `localNetwork`.

## Limits to know about

- Proxy settings from the environment are ignored: a proxy would look names up
  itself, past the address check.
- A thread that will not stop keeps one CPU core busy until it ends or Iwaks is
  closed.
- The script runs inside the Iwaks process, so a bug in QuickJS itself would not
  be contained. A separate process would be the next step if that is ever needed.

## Verification

- 17 new tests against a server on this computer; every limit has an extension
  that breaks it. CI contacts nothing else.
- By hand: `cargo test -p iwaks-extensions -- --ignored` fetches
  `https://example.org`.
