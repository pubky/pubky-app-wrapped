# Rust SDK change this app needs: a proxy and an onion transport

The app keeps all of its traffic in Rust and runs Arti in-process behind a loopback SOCKS5 listener
(`crates/tauri-plugin-pubky/src/tor.rs`). Public reads already follow the Tor mode, because the plugin builds its
own reqwest clients for them (`net.rs`). Sign-in, the grant session and owned storage run on the Rust SDK
(`pubky` 0.20), which builds its reqwest clients internally with no proxy hook and has no onion transport. So today
they go direct in every mode, and the plugin refuses them in "everything" mode (`tor-unsupported`,
`sessionTraffic: "refused"` in `tor_status`) instead of letting them leave Tor.

This note lists what one upstream PR to `pubky/pubky-homeserver` (`pubky-sdk/`) has to contain so that the session
path can follow the same routes and the reads can move back onto the SDK. It ports the Tor proof branch on a fork
of `pubky/pubky-core` (2026-05/06) to the current SDK layout. Nothing has been opened upstream; the owner decides
when.

## 1. A proxy option applied to both reqwest clients

`PubkyHttpClientBuilder::build` (`src/client/core.rs`) creates two clients: `http`, from
`reqwest::ClientBuilder::from(pkarr.clone())`, which resolves z32 hosts through pkarr and verifies PubkyTLS, and
`icann_http`, with webpki roots, for ICANN hosts, the HTTP relay used by grant flows, and anything else.

- Add `PubkyHttpClientBuilder::proxy(reqwest::Proxy)` (native only), applied to both builders. Taking a
  `reqwest::Proxy` rather than an address lets the caller pass `Proxy::custom`, which this app needs: the closure
  picks a SOCKS username per target host (one Arti circuit per homeserver) and `socks5` for PubkyTLS hosts versus
  `socks5h` for names, so no ICANN or onion name reaches a local resolver.
- Enable reqwest's `socks` feature in `pubky-sdk/Cargo.toml`.
- The proof built a third client for onions only (`tor_socks_proxy`, `socks5h`). With a proxy on both clients that
  client is not needed: onion requests are plain HTTP and can go over `icann_http`.
- The pkarr relay client is separate. `PubkyHttpClientBuilder::pkarr(|b| ...)` already lets a caller give it a
  reqwest client and `no_dht()`; document that a Tor caller must do both (Mainline is UDP, which Tor does not carry).

## 2. An onion transport from the priority-20 SVCB record

`TransportResolver` (`src/client/http_targets/native.rs`) reads a homeserver's HTTPS/SVCB endpoints and picks
`ResolvedTransport::PubkyTls` or `Icann { domain, port }`. A homeserver run with the proof's `endpoint_mode =
"hybrid" | "tor_only"` publishes an extra SVCB record with an `.onion` target at priority 20 (PubkyTLS is 1, ICANN
is 10).

- Add `ResolvedTransport::Onion { host, port }` for a target ending in `.onion`, and stop treating such a target as
  ICANN.
- Build the request as `http://<onion>:<port>/...` with the `pubky-host` header set to the user, as the ICANN path
  does. Plain HTTP is enough: the onion address authenticates the server. PubkyTLS over an onion fails today
  because pkarr verifies the handshake against the host name; the proof proposes verifying against the z32 the
  request was made for, which is a separate pkarr change and not required here.
- Without a proxy, an onion-only homeserver must fail with a clear error ("needs a Tor proxy"), never fall back to
  a direct IP.
- Ordering: with a proxy, prefer the onion (no exit relay needed inside Tor); without one, keep today's order. The
  proof's `tor_only_transport` (ignore direct IPs) becomes "with a proxy, never connect to a direct endpoint
  outside it", which item 3 gives for free.
- Port the proof's resolver tests: onion-only packet, hybrid packet, and a user packet whose `_pubky` record names a
  homeserver that publishes the onion (the proof follows that hop in `resolve_homeserver_z32`).

## 3. No direct probe when a proxy is set

When a homeserver publishes both a direct endpoint and an ICANN one, `resolve_from_pkarr` calls `probe_reachable`,
which opens a raw `tokio::net::TcpStream` to the direct address with a 1.5 s timeout. That connection bypasses any
proxy, so in "everything" mode it would announce the user's IP to the homeserver before the real request goes
through Tor.

- Skip the probe when a proxy is configured. Order the endpoints by priority instead and let the first failed
  connect, through the proxy, move on to the next one, which is what the plugin's read path does.
- A unit test: with a proxy set, resolution never calls the probe (inject the probe, or assert on a listener that
  must see no connection).

## What the app does once it lands

The plugin builds the SDK client with `proxy(Proxy::custom(...))` and a relay-only pkarr client through Arti,
rebuilt on each mode switch like its own clients, drops the `tor-unsupported` refusal, and moves the public reads
from its own reqwest stack onto the SDK. `sessionTraffic` then follows the mode.
