# Test repo

Extensions to try the Repo page with. They contact nothing.

1. `npm run test-repo`
2. `npm run tauri dev`, open Repo and add `https://iwaks-test.invalid/registry.json`
3. For an update: `npm run test-repo:update`, then *Check for updates*

`npm run test-repo:archive` puts the Internet Archive extension there instead. It is
read from the `iwaks-extensions` repo in the folder next to this one, and does contact
archive.org when used.

The address works in debug builds only; a release build treats it like any other
address and finds nothing there.
