---
title: "A guide and a template, so that anyone can make a repo"
labels: ["documentation", "priority:P2", "area:extensions"]
milestone: "v1.3.0"
status: "done"
---

## Summary

Iwaks accepts a repo from anyone, but nothing told anyone how to make one. The
only tools for it needed Rust and the Iwaks source.

## Outcome

- **`docs/extensions.md`**: from an empty repo to an installed extension, every
  field and limit, and what each refusal means.
- **`docs/extension-template/`**: a whole repo to copy. Its example finds songs in
  a list on the author's own website.
- **Only Node.js is needed**, without packages: `npm test` offline, `npm run try`
  against the real service, `npm run pack` for the `.iwx` files and the registry.
- `npm run try` also asks for the first bytes of every download and cover, so a
  host missing from `domains` shows before anything is published.

## Limits to know about

- `npm run try` uses Node's engine, not QuickJS. It leaves out what Iwaks does not
  have, but does not enforce the memory limit or the guard for local addresses.
- The links in the guide and the template work once this is on `main`.

## Verification

- New Rust tests run the example in the real sandbox, and open what the Node tool
  packed with the code that installs extensions. CI also runs the template's own
  tests.
- `npm run try` with the Internet Archive extension against archive.org: search and
  resolve work, and without `*.archive.org` it names the missing host.
