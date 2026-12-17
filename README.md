# pubky-app-wrapped

Pubky apps for desktop (Linux, macOS, Windows) and mobile (Android), on Tauri v2. It hosts Pubky apps (pubky-app
now, the marketplace later), each in its own window and origin, over one Rust plugin that owns the network, Tor and
the session. The webview never talks to the outside: every request goes through the plugin, and the session
credential lives in the OS keychain, never in JavaScript.

## Layout

| path | what |
|---|---|
| `src-tauri/` | the shell: app registry (`src/apps.rs`), one custom scheme and window per app, deep links, capabilities |
| `crates/tauri-plugin-pubky/` | the plugin: the Rust `pubky` SDK, Arti behind a loopback SOCKS listener, session, per-app write scopes |
| `crates/tauri-plugin-pubky/guest-js/` | `@pubky/tauri-plugin-pubky-api`, the typed bindings apps call |
| `apps/pubky-app/` | submodule, `https://github.com/pubky/pubky-app` on `feat/indexer` |
| `perf/` | pubky-app's local index against its Nexus twin on a local testnet stack, run by `.github/workflows/perf.yml` |
| `src-tauri/shell-dist/` | the empty page Tauri requires as `frontendDist`; apps are served from their own schemes |

Each app is built as a static export with `NEXT_PUBLIC_PLATFORM=tauri` into `apps/<app>/out`, which the shell embeds
at compile time. So `apps/pubky-app/out` must exist before the shell compiles.

## Build

```sh
git submodule update --init
npm ci
npm run app:social            # static export of pubky-app into apps/pubky-app/out
npm run tauri dev             # or: npm run build
```

The export bakes the network config in, so `app:social` needs the `PUBKY_RUNTIME_*` variables pubky-app's build
requires; CI sets the staging ones (`.github/workflows/ci.yml`). Linux needs `libwebkit2gtk-4.1-dev`,
`libsoup-3.0-dev`, `librsvg2-dev`, `libayatana-appindicator3-dev`. The icon set in `src-tauri/icons` comes from
`npx tauri icon src-tauri/icons/icon.png`; rerun it when the source icon changes.

## Status

Arti bootstraps at launch from the app data dir behind a loopback SOCKS listener (`tor_status`, `tor_watch`,
`tor_set_mode`). Public reads (`pkarr_resolve`, `events_read`, `events_subscribe`, `storage_get`,
`storage_get_many`, with `request_cancel` and `low` priority queued behind other reads) run on the plugin's own
reqwest clients: `.onion` endpoints through Arti, the rest direct or, in "everything" mode, through Arti too.

Sign-in (`auth_start`, `auth_resume`, `auth_cancel`, `session_get`, `session_watch`, `session_signout`) and owned
storage (`storage_put`, `storage_delete`, `storage_list` and the lock commands, each checked against the calling
window's write scope) run on the Rust SDK's grant flow. The SDK takes no proxy yet, so this traffic is direct in
"onion-only" and "off" and refused with `tor-unsupported` in "everything" (`sessionTraffic` in `tor_status`).
`docs/sdk-proxy-pr.md` lists the SDK change that lifts this. The grant credential and a sign-in still waiting for its
signer are kept in the OS credential store (Keychain, Credential Manager, Secret Service, Android Keystore-encrypted
preferences): the session is restored at launch and a pending sign-in resumes, the page reattaching with
`auth_resume`. Without a store both last until the app quits (`persisted: false`). `session_watch` streams the session
on every change, for the contract's `onChange`.

`service_fetch` reaches only the origins in the calling app's registry entry (homegate, from the same
`PUBKY_RUNTIME_HOMEGATE_URL` the export bakes in, so the shell needs it at compile time too), routed by Tor mode like
reads. `/_pubky/` media goes from the scheme handler to the page (`media_serve`, answered with `media_respond`), and
answers are kept on disk until sign-out. `file_save` opens the OS save dialog from Rust. The scheme handler serves each
page with a CSP that lists the hashes of exactly its inline scripts, computed at build time from the export
(`src-tauri/build.rs`); no `'unsafe-inline'` for scripts.

The session runs end to end in CI against a local `pubky-testnet` with a test signer
(`crates/tauri-plugin-pubky/src/testnet.rs`, the testnet as its own process), once with a Secret Service and once without. Tests
against real homeservers and the Tor network are ignored tests (`crates/tauri-plugin-pubky/src/live.rs` lists their
variables); the `live` CI job runs them and never blocks.
