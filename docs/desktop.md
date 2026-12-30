# Desktop and mobile apps

## Desktop (Tauri 2, `apps/desktop`)

`scripts/desktop.sh` (or `just desktop`) builds the release engine, copies it in as the `chausar`
sidecar, builds and copies `ui/dist`, and bundles
`dist/desktop/Chausar.app` and the `.dmg`, ad-hoc signed. `the optional local Chausar.command launcher`
opens the app (and builds it the first time).

What the shell does:

- Attaches to the engine already running for the home, or starts one detached. If it dies the
  supervisor starts it again within about 3 s; if its version differs from the bundled one it is
  replaced. A damaged database brings up a choice: the latest backup, empty data, or later.
- Hands the UI its address and owner token through an initialisation script that runs only on the
  app's own origin, never in a URL or on disk.
- Closing the window hides it; work carries on. Quit asks whether to keep work running or stop it.
- Menu bar: the two-tile logo, still when idle, the second tile stepping (at most twice a second,
  not at all with reduced motion) when work runs, and a small dot when something needs you. The
  menu shows what is running, opens windows, the compact always-on-top window
  (Cmd+Shift+Space), and Start at login.
- Notifications for new approvals open that approval; the dock badge counts only what needs you.
- `chausar://open/<path>` and `chausar://pair?code=...` deep links; dropped files reach the UI as
  a `files-dropped` event.
- Window size and place are remembered; any number of windows.

Testing a build without touching your own data: `CHAUSAR_HOME=$(mktemp -d)
CHAUSAR_ADDR=127.0.0.1:48860 CHAUSAR_KEY=file dist/desktop/Chausar.app/Contents/MacOS/chausar-desktop`.

### Verify a Mac build locally

From the source used for the build, run `node scripts/check-desktop-package.mjs dist/desktop --require-media --frontend apps/desktop/frontend`. Use `dist/desktop/next` for a staged upgrade. For another revision, give the exact short build id with `--commit` and use that revision's source and frontend.

The check reads the build marker, engine version, app metadata, bundled interface, playbooks, media tools, licences and signatures without running the app. Omit `--require-media` for an intentionally minimal build. A local signature is sufficient for this check. Add `--distribution TEAMID` to require Developer ID signatures for your team and the hardened runtime. Verify notarisation and test an actual update separately.

### Organization browser sign-in

The administrator of the computer running Chausar can enable organization sign-in for a Google
Workspace domain. Create a **Desktop app** OAuth client in the organization's Google Cloud
project with the consent audience set to **Internal**. Supply the Workspace domain, client ID
and client secret as JSON on standard input to `chausar call account.configure_organization -`
from the host computer. Keep the client secret out of command arguments and shell history.
Chausar stores the registration in its vault.

```json
{
  "disable": false,
  "google_workspace": {
    "domain": "office.example.test",
    "client_id": "YOUR_CLIENT_ID.apps.googleusercontent.com",
    "client_secret": "YOUR_CLIENT_SECRET"
  }
}
```

With **This computer** selected, reopen **Settings → Email account** and choose
**Sign in with Google Workspace**. Finish in the default browser within five minutes, then
return to Chausar. The browser opens Google's sign-in page. Chausar confirms the Workspace
domain and verified email through Google before creating the local account session. The email
address must use the configured domain. The local session lasts one hour and grants no device,
workspace or owner permissions. Google remains responsible for organization login and MFA.

Cancel in Chausar to stop the current attempt. To disable the feature, send `{"disable":true}`
on standard input to the same host command. Disabling or replacing the registration cancels
pending attempts and ends the active organization session. Organization sign-in supports the
installed desktop with its bundled loopback engine and Google Workspace.

### Desktop updates

Settings → This device → App updates shows the installed version. Local builds have no
release key or update address and need manual replacement.

When the running app resolves into the Nix store, update it through the Nix
profile or system configuration that supplied it. For a Debian or RPM package,
check your system’s package manager. If Chausar cannot replace its copy, use
the original source or ask your administrator. Quit and reopen Chausar after
updating, then check the version here. The app does not contact a release
service, stage a download or offer installation on these copies, even with
saved consent from another build.

On a writable signed app with in-app updates, choose **Check for updates** to look for a newer version.
**Check for updates at launch** allows a daily check when the app opens.
**Download updates in the background** is a separate choice. Turning it off can
stop a background download. A verified download stays in memory while Chausar is open.
If you quit before installing, check again after reopening. If the launch check
fails, reconnect and use **Check for updates** to retry without waiting a day.

A shortcut above Settings opens the pending version for review. It reads local
status only. Opening the shortcut never starts a check, download or restart.
A changed release, failed verification or failed installation needs a fresh check.

Save work in every window before **Install and restart**. The version and signature
must still match the offer. After a busy warning, **Restart when work finishes**
waits on this screen. Leaving the screen cancels the wait and keeps the download.
The [desktop tests](../ui/tests/e2e/desktop-updates.spec.ts) use a local stand-in
for the native update service.

#### Before publishing a release

1. Bump the version in `apps/desktop/src-tauri/tauri.conf.json`. A GitHub tag must match it
   exactly, including the leading `v` on the tag. Use `UPDATER=1` for signed builds. The
   release workflow sets this automatically. Local builds leave it unset.
2. Configure repository variables and secrets below. Never commit signing credentials.
   The public key must be the Tauri public key for the password-protected release key pair.
   Keep it stable across releases so installed copies can verify the next package.

| Required for | Configuration |
|---|---|
| Updates | Set repository variables `CHAUSAR_UPDATE_URL` (public HTTPS address of the static feed, without query parameters) and `CHAUSAR_UPDATE_PUBLIC_KEY`. Set secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. |
| macOS | Set secrets `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` (Developer ID Application), `APPLE_ID`, `APPLE_PASSWORD` (app-specific) and `APPLE_TEAM_ID`. |
| Windows | Provide a Windows runner with an installed Authenticode certificate. Set variables `WINDOWS_SIGNING_RUNNER` (runner label), `WINDOWS_CERTIFICATE_THUMBPRINT` and `WINDOWS_TIMESTAMP_URL` (HTTPS). A stock runner lacks the certificate. |

3. Run `node --test scripts/desktop-updates.test.mjs` to exercise the release checks locally
   with synthetic metadata. The workflow packages artifacts for review. It checks the
   presence, freshness, signing key identifier and version metadata of signature files
   before upload. These checks do not verify the package bytes.
4. The workflow does not host the feed or publish updates. Test installation in an isolated
   copy of the previous signed version first. Publish immutable packages to HTTPS and then
   publish Tauri's static feed containing `version` and `platforms`. For every supported
   platform, architecture and installer type, include its HTTPS `url` and the full contents
   of its corresponding `.sig` as `signature`. Verify **Check for updates** and restart on
   each supported platform before making the feed available to users.

Until the app is signed with a Developer ID, the engine key goes in the macOS keychain through
`/usr/bin/security` so unsigned rebuilds do not prompt each time (`docs/operations.md`).

Linux (`deb`, `rpm`, `AppImage`) and Windows (`nsis`, `msi`) bundles are configured and built by
the release workflow; they were not built on this Mac.

## Phone

The engine serves a web app: manifest, icons, a service worker that keeps the shell and the last
read data for offline viewing, and `/pair` for pairing with the phone's camera (scan the QR from
`devices.pair_start`). Web push needs the engine reached over HTTPS (see `deploy/README.md`); the
service worker handles push and notification clicks, but subscribing and sending are not built
yet, because sending goes through the browser vendor's push service and nothing may leave this
machine while building.

Tauri mobile is not scaffolded: `tauri ios init` needs full Xcode (only the Command Line Tools are
installed here) and an Apple Developer team for signing; `tauri android init` needs the Android
SDK and NDK, which are not installed. With those in place, `npx tauri ios init` and
`npx tauri android init` in `apps/desktop` are the next step; the shell's code already marks the
desktop-only plugins with `cfg(desktop)`.

### Background reviews

The owner can configure background reviews from Home's primary agent menu or
Settings → Servers. Choose an active agent with an explicitly assigned
OpenAI API account and a priced model. Agree to the account, model and daily
USD spending cap for this workspace. A changed provider, model or credential
requires a fresh agreement. The previous server-wide summaries switch grants
no spending permission. Workspace transfers require a fresh agreement on the
receiving engine.

Eligible idle summaries, automatic learning reviews and automatic follow-up
suggestions share the cap. Each request reserves its maximum standard-tier
model charge before dispatch. Chausar uses a single text request with an output
token limit and no automatic retry. Reported usage replaces the reservation when
the charge is known. Uncertain calls keep their reservation until the next UTC
day. Accounts and models without an enforceable cost ceiling stay paused.
Provider-reported plan blocks still apply. Subscription capacity is not a
supported budget because these providers do not expose a per-request bound
against their plan allowance.

The separate notice checkbox allows private in-app notices when a follow-up
suggestion is ready. Suggestions stay in the originating chat. Home's daily
update count continues to control how many source items appear.

### Nix and tiled Linux desktops

On an x86-64 or ARM64 Linux machine with Nixpkgs, use a trusted Chausar Debian bundle built for this release and architecture. Run `nix-build deploy/nix --arg deb /absolute/path/to/chausar.deb`, then `./result/bin/chausar-desktop`. The derivation checks the architecture and version and keeps the engine, web UI and playbooks together. Update through the same Nix profile or derivation. Verify the bundle’s provenance before installation. A version check alone cannot establish it.

On Wayland the compositor chooses where the desk and chat dock appear. On Hyprland, Sway, i3, bspwm, niri and river it also chooses their size. Use compositor rules for floating placement. On ordinary X11 desktops Chausar still restores saved positions. The portable staging test is `sh deploy/nix/test-stage.sh`. Native startup, desktop links and compositor placement need a Linux session.
