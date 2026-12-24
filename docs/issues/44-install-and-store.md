---
title: "Install, update, disable and remove extensions; encrypted secrets"
labels: ["enhancement", "priority:P1", "area:extensions", "area:security"]
milestone: "v1.3.0"
status: "done"
---

## Summary

Keeps repos and installed extensions, and changes them safely
(`docs/design-v1.3.0.md` §5.5). The Repo page (#45) is the first to use it.

## Outcome

- **Install in two steps** (`store.rs`): `prepare` downloads and checks, `install`
  saves that same package after the user approved it. Nothing is downloaded again
  in between.
- **Update** keeps settings, storage and the on/off state. If any step fails, the
  old version stays exactly as it was.
- **Remove** takes settings and storage along. Removing a repo leaves its
  extensions installed.
- **One id belongs to one repo.** Another repo cannot offer an "update" for it and
  be handed the first one's tokens.
- **Secrets** are encrypted with DPAPI, and are never sent back to the UI. Each is
  tied to its extension and setting. A setting whose type changes in an update
  starts empty, so a secret cannot come back as visible text.
- **Schema v6** adds `repos`, `extensions` and `extension_settings`, and only adds.
  As before, the file is backed up first (`iwaks.db.v<N>.bak`).

Changed from the design: the code is stored in the database, not in a folder per
version. Replacing it is then one transaction.

## Limits to know about

- DPAPI protects a copied database or backup. Other programs running under the
  same Windows account can still read the secrets.
- On another computer or account the secrets count as not set and have to be
  entered again.

## Verification

- 8 new tests in `crates/extensions`: the full cycle, a failed update at four
  different points (the last inside the database), a repo that turns bad, a
  take-over attempt, and secrets from the form to a running script.
- Migration tests now cover v1 to v5.

## For later items

- #45: `minAppVersion` is compared with the version in `Cargo.toml`, which stays
  0.3.0 until the release.
- #47: keep one `Sandbox` per extension, so a stuck call is noticed; save
  `Output::storage` with `save_storage`.
