# Kairo

Kairo is a **mobile-first, Pixel-inspired universal graphical computing environment** that operates real remote operating systems (starting with Linux VPS hosts) without replacing or re-imaging them.

You connect from the Kairo Android app, authenticate securely, and enter **Kairo OS** — a native Android shell (Kotlin + Jetpack Compose + Material 3) layered over real remote files, terminals, services, system controls, and adaptive remote GUI applications.

```
Kairo Mobile / Kairo OS (Android: Kotlin + Compose + Material 3)
        ▲
        │  Kairo Protocol (TLS WebSocket / Reverse Tunnel)
        ▼
   kairo-agent (Remote Linux Host — native OS preserved)
        ├── KairoCore (ManagedUserspace, Host/Managed FS, Packages, Services, Config, Dots, Audit)
        ├── Platform Adapters (kairo-bridge + kairo-discovery: systemd/openrc, apt/pacman)
        └── Kairo Graphics & Input (X11/Xvfb -> evolving to codec-aware H.264 + Wayland follow-on)
```

> **Note on existing desktop/web clients:** [`apps/kairo-web`](apps/kairo-web) and [`apps/kairo-desktop`](apps/kairo-desktop) are **frozen** as legacy clients while Kairo transitions to Android. They are preserved on disk without deletion, and `apps/kairo-desktop/src-tauri` is decoupled from the root Cargo workspace (`exclude`) so backend builds do not require desktop WebKit/sidecar setup.

## Workspace Layout

| Path | Status | What it is |
|---|---|---|
| `crates/kairo-common` | Active | Shared IDs, errors, workspace lints (`unsafe_code = deny`, `unwrap_used = deny`) |
| `crates/kairo-protocol` | Active | Wire protocol: protobuf messages (`proto/kairo/v1/*.proto`) + 20-byte framing |
| `crates/kairo-transport` | Active | WebSocket (`rustls`) + reverse tunnel client + fallback |
| `crates/kairo-discovery` | Active | Read-only host probing (`os_info`, `hardware`, `packages`, `init`, `isolation`, `display`) |
| `crates/kairo-bridge` | Active | Platform adapter traits (`apt`, `pacman`, `systemd`, `openrc`, `CommandRunner` mocks) |
| `crates/kairo-core` | Active | Managed userspace, checksummed state store, traversal/symlink-safe `FilesystemApi`, packages, services, config, dots, audit |
| `apps/kairo-agent` | Active | Remote host agent: WS/tunnel listener, PTY, FS, process/app manager, X11 GUI backend, logging |
| `apps/kairo-cli` | Active | Headless `kairo` operator CLI |
| `apps/kairo-web`, `packages/kairo-runtime` | Frozen | Legacy React web shell + TS protocol client (retained for reference; no new shell features) |
| `apps/kairo-desktop` | Frozen | Legacy Tauri desktop wrapper (excluded from default Cargo workspace) |
| `apps/kairo-android`, `crates/kairo-client-ffi` | Planned (Phase 1/3) | Kotlin + Jetpack Compose Kairo OS app + Rust UniFFI client core ([`engineering/ANDROID_BUILD_STRATEGY.md`](engineering/ANDROID_BUILD_STRATEGY.md)) |
| `engineering/` | Active | Roadmap, architecture, security blockers, ADRs, status, test matrix, handoff |

## Building & Testing the Rust Backend

Prerequisites: Rust 1.96+ (`edition = "2024"`) and `protoc` (`protobuf-compiler`).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace
cargo test --workspace
```

For headless X11 remote surface tests on Linux (`apps/kairo-agent/tests/remote_surface_test.rs`), install `xvfb xterm x11-utils x11-xserver-utils xfonts-base` (configured automatically in `.github/workflows/rust-ci.yml`).

Android APK builds run in GitHub Actions free-tier CI rather than on low-storage dev boxes — see [`engineering/ANDROID_BUILD_STRATEGY.md`](engineering/ANDROID_BUILD_STRATEGY.md).

## Security Status (Pre-Release Notice)

**Do not expose `kairo-agent` directly on the public internet yet.** Phase 1 blocks external exposure until all open security defects recorded in [`engineering/SECURITY_REVIEW.md`](engineering/SECURITY_REVIEW.md) are resolved (token logging, TLS listener wiring, token expiry/revocation, authenticated `Read` level, and routing `session.rs` through `KairoCore::fs()`).

## The `kairo` CLI

The CLI operates the managed userspace of the machine it runs on (default data dir `~/.kairo`, override with `--data-dir`; add `--json` for machine-readable output):

```sh
kairo status
kairo config apply system.json
kairo pkg list
kairo svc list
kairo dots save ~/my-dots
```

## Documentation

Start at [`engineering/INDEX.md`](engineering/INDEX.md) for the active roadmap ([`MASTER_ROADMAP.md`](engineering/MASTER_ROADMAP.md)), architecture ([`ARCHITECTURE.md`](engineering/ARCHITECTURE.md)), security blockers ([`SECURITY_REVIEW.md`](engineering/SECURITY_REVIEW.md)), and transition report ([`KAIRO_TRANSITION.md`](KAIRO_TRANSITION.md)).
