# A separate Chausar window for each checkout

Use this when two changes need to run side by side. A checkout has its own local
engine, files and sample business. Each window shows an eight-character code in
its title that matches the terminal. The installed app stays separate.

## Start

Use the normal desktop build tools and Node 22 or later. In a new checkout,
prepare the UI once. The launcher builds offline, so a machine missing the Rust
dependencies needs the two fetches once before starting.

```sh
(cd ui && npm ci)
cargo fetch --locked
cargo fetch --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
node scripts/dev-profile.mjs
```

For automated checkout setup, run `node scripts/dev-profile.mjs --bootstrap-only`.
It builds the current interface, engine and native window, starts a local engine,
loads the example and checks that the window has the right profile, local access
policy and bundled interface. It stops the engine without opening a window.

In **Cedar Studio · sample**, open **Files** and edit **Launch notes.md**, or
inspect **Mira** in **Agents**. Close the window. Start the command again to
continue where you left the work. Turning the example into your own local test is
fine. An example you edit or delete stays edited or deleted. Browser preferences
and unsent drafts in the private webview can disappear on close.

## What stays separate

The checkout's canonical path determines the profile under `.run/dev-…`, ignored
by Git. Switching branches in the same folder keeps that profile. Another worktree
in a different folder gets a different one. The launcher refuses another simultaneous
window for the same profile. If the launcher was forcibly killed, check the process
ID in the indicated `launch` file and confirm its engine has stopped before removing
only that stale file.

The launcher passes the app and engine private home folders, a separate Codex
folder and local file keys. It leaves out inherited provider keys, normal account
settings and remote addresses. The window accepts the bundled app and connects
only to its own engine on this computer. Closing it or interrupting the launcher
also stops that engine. No desktop-wide shortcuts, startup items, tray controls,
updates or custom links are registered by this example.

Use invented data. The seed makes no AI calls and grants no sending or spending
permissions. This is a real engine with the ordinary ability to run tools. It
does not isolate untrusted code from the operating system. Do not add personal
accounts or turn on live services. Keep the private profile folder out of
archives and shared files.

## Check

After the first build, run `node --test scripts/dev-profile.test.mjs`. The
tests run two engines at the same time, check that a key from one is refused by
the other, and verify that saved work survives a restart. They also cover
duplicate launches, linked folders and cleanup if the window fails.
