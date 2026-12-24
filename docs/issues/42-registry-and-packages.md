---
title: "crates/extensions: registry parsing and .iwx validation"
labels: ["enhancement", "priority:P1", "area:extensions", "area:security"]
milestone: "v1.3.0"
status: "done"
---

## Summary

The first part of extensions (`docs/design-v1.3.0.md` §5.1, §5.2): deciding
whether something downloaded from a repo may be used at all. No network, storage
or UI yet; nothing in the app calls the crate so far.

## Outcome

- **Repo address** (`registry_url`): a GitHub repo, folder or file page, a raw
  link, or any other HTTPS link. A bare repo means `registry.json` on its default
  branch. Different ways to write one GitHub file give one address.
- **Registry**: another app's format is named as such, and a newer format asks
  for a newer Iwaks. One faulty entry refuses the list and says which one.
- **Package**: size, then SHA-256, then the ZIP. Only `manifest.json`, `index.js`
  and `icon.png` may be in it. Sizes are counted while unpacking, and the id and
  version must be the ones the registry offered. Contents stay in memory, so no
  path from the ZIP reaches the disk.
- **Manifest**: ids are safe Windows folder names; names cannot hold hidden or
  text-reversing characters; look-alike domains show as `xn--`. Local names and
  IP addresses need `localNetwork`.

Limits: registry 1 MB and 500 entries; package 5 MB; manifest 64 KB; script 2 MB;
icon a PNG of 256 KB and 1024x1024; 20 domains; 20 settings.

Decided here, as the design left it open: a setting is
`{ "key", "label", "type" }`, with type `text`, `secret` or `toggle`.

## Verification

- 19 unit tests, with ZIP bombs, path tricks and a package cut at every byte.

## For later items

- #43: a permitted name can still resolve to a local address, so the client has
  to check the IP address. `*.co.uk` is accepted as a pattern; the permission
  dialog shows it.
- #45: show `ExtensionError` messages as they are. `friendlyError` in the
  frontend would replace them with a general one.
