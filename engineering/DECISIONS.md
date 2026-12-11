# Kairo Engineering Decisions

Append-only ADR log. Superseded decisions stay here with their replacement noted.

## ADR-0001 - Establish the engineering/ documentation system
- **Date:** 2026-11-11
- **Decision:** Maintain MASTER_ROADMAP, ARCHITECTURE, IMPLEMENTATION_STATUS, SECURITY_REVIEW,
  TEST_MATRIX, DECISIONS, HANDOFF at the repo root as project infrastructure.
- **Context:** Autonomous multi-phase development needs persistent memory that survives sessions.
- **Consequences:** Docs must be updated during work, not after; the code and test results always
  win over the docs when they disagree.

## ADR-0002 - Commit the pre-existing uncommitted work as the baseline
- **Date:** 2026-11-11
- **Decision:** The working tree contained 89 changed entries (60 modified, 6 deleted, 23 untracked
  including three whole crates: kairo-bridge, kairo-core, kairo-discovery, plus new protos, a web UI
  rework, and Docs/). This work is required by the workspace `Cargo.toml` and cannot be built or
  tested without. It is verified (workspace check + tests) and then committed as baseline commits,
  kept separate from subsequent engineering work.
- **Context:** Directive §6 forbids including pre-existing user changes without authorization; the
  repository owner instructed "do it" for the ownership directive, and no coherent engineering
  baseline can exist while the crates under test are untracked.
- **Alternatives:** Leave everything uncommitted (violates the commit discipline; risks losing
  work); stash/discard (forbidden - would discard working code).
- **Consequences:** Git history shows the baseline import as its own commits. No force-push; push
  only after verification.

## ADR-0003 - Linux verification runs on an InstaBox Debian 13 machine
- **Date:** 2026-11-11
- **Decision:** Use the owner-provided InstaBox account (agent-browser template = Debian 13 with
  Rust 1.99/Node 22/pnpm/Docker, 4 vCPU, 8 GiB) as the Linux integration host. The API key is stored
  **outside the repository** at `%USERPROFILE%\.instabox\api_key` and never committed.
- **Context:** Development host is Windows; the production scope requires real Linux verification
  (apt/systemd paths, headless install, managed packages). The free plan only allows the
  agent-browser/android/omarchy/ci templates; `universal` was rejected by the API (403).
- **Alternatives:** WSL (no systemd by default, not a clean host); GitHub Actions only (slower
  loop); Docker on Windows (container, not host semantics).
- **Consequences:** Machines auto-pause after 30 min idle; exec calls cap at 600s so long builds
  run with nohup + polling. Machine id and setup live in HANDOFF.md.

## ADR-0004 - Extend the existing architecture; no rewrite
- **Date:** 2026-11-11
- **Decision:** New production scope (userspace, declarative config, dots, real packages, runtime,
  CLI) is implemented inside/alongside the existing crate structure: kairo-core for platform APIs,
  new crates only where a distinct boundary is justified (config engine, dots, runtime, cli).
  Existing agent/transport/protocol/web behavior is preserved.
- **Context:** The existing stack compiles and has real tests; a rewrite would discard working,
  verified functionality for preference.
- **Consequences:** Managed package semantics change (SEC-04) with tests updated to the new
  contract, not deleted.

## ADR-0005 - Managed packages must install real artifacts with integrity checks
- **Date:** 2026-11-11
- **Decision:** Managed installation = acquire artifact (source), verify checksum, unpack/install
  into the managed root, write a persisted receipt; remove = reverse via receipt. A package is
  installed only after its artifact is on disk and verified. Host package operations stay native.
- **Context:** Current implementation records names in memory (SEC-04); the directive explicitly
  forbids registry-only installs.
- **Consequences:** Requires persistent package store (M3), dependency ordering, and rollback
  support in M6.
## ADR-0008 — Managed services are supervised real processes; one core per agent process
- **Date:** 2026-11-11
- **Decision:** A `ServiceSupervisor` in kairo-core launches managed services as real child
  processes with restart policies (never / on-failure-with-cap / always), streaming their output
  into the userspace logs directory, and persisting definitions (name, command, args, env,
  working dir, policy, autostart) via the state store. Stop is SIGTERM with a 5 s grace period
  then SIGKILL on Unix; immediate termination on Windows (no portable graceful-stop API without
  console integration). The agent's Server owns ONE KairoCore shared by all sessions.
- **Context:** The in-memory managed-service toggles (SEC-05) were neither real nor persistent;
  per-session KairoCore instances would race on the same persisted state files.
- **Alternatives:** systemd units for managed services (makes systemd mandatory — forbidden),
  Docker (forbidden as a requirement), per-session supervisors (state races).
- **Consequences:** adds unix-only `libc` for SIGTERM; the workspace-wide `unsafe_code = deny`
  lint is overridden for the single, documented `libc::kill` call. HTTP health checks for
  services are deferred (process-liveness is the v1 health model).

## ADR-0009 — Declarative configuration applies files, packages and services idempotently
- **Date:** 2026-11-11
- **Decision:** A versioned `ConfigDocument` (schema v1) carries three sections — managed files
  (path relative to the userspace root + UTF-8 content + optional Unix mode), managed packages
  (reusing package manifests), and managed services (reusing service specs). `apply` validates the
  whole document first (version, names, paths, duplicates), then applies files (with in-memory
  backups and rollback on later failure), packages (dependency-ordered, individually
  transactional), then services (stop-before-redefine, start when autostart). Every step reports
  Applied/Skipped/Failed; re-applying an in-sync document changes nothing. The applied document is
  persisted in the userspace state store. `drift` compares a document against live state without
  changing anything.
- **Context:** M4 requires desired-state semantics over the M3/M6/M7 subsystems.
- **Alternatives:** all-or-nothing rollback including packages (requires staging every artifact
  before applying anything — deferred), section-scoped dependencies (deferred to schema v2),
  YAML/TOML documents (JSON now; the CLI can add formats later).
- **Consequences:** file rollback is exact; a partially applied package/service set stays applied
  and is visible in the report (each step is individually transactional). Schema v2 will need a
  migration path through the state store's kind check.
## ADR-0010 — Kairo Dots touch host home files behind an authorization gate
- **Date:** 2026-11-12
- **Decision:** Dotfile profiles apply into the user's real home directory (paths are
  home-relative), which deliberately crosses the managed-root boundary. Protections: applying
  over an existing *unmanaged* file requires explicit authorization per apply; every overwritten
  original is copied into the userspace `dots-backups/` tree; `restore` uses those backups (and
  removes files Kairo created); drift detection compares the last-applied rendered content.
  Profiles layer over an inherited base, render `{{var}}` templates (undefined variables are
  errors, never silently kept), and are git-backed: export inits+commits, import clones.
- **Context:** Dotfile management is the point of Kairo Dots; confinement to the managed root
  would make it useless. The authorization gate implements the directive's "never overwrite host
  dotfiles without explicit user authorization".
- **Alternatives:** symlink farm (stow-style — reversible but surprising on Windows), hardlinks
  (fragile across editors), copying without backups (violates rollback requirements).
- **Consequences:** The host home is a new trust surface: documented in SECURITY_REVIEW; the
  restore path is the tested rollback. Templates that reference undefined variables fail the
  apply instead of rendering placeholders.

## ADR-0006 - Integrity-checked state store primitive in kairo-core
- **Date:** 2026-11-11
- **Decision:** Persistent state is stored as JSON envelopes `{kind, generation, data, checksum}`
  (SHA-256 over kind + generation + canonical JSON of data), written atomically via temp+rename.
  A file failing its checksum or parse is quarantined as `<name>.corrupt-<timestamp>` and treated
  as absent; recovery is a fresh generation 1. Schema-kind mismatches and schema-drift errors are
  hard errors, not silent resets.
- **Context:** M3 userspace, M4 configuration, M6 package receipts and M7 service definitions all
  need the same durability/integrity semantics; process-local state was catalogued as SEC-05.
- **Alternatives:** sqlite (heavier, new dependency class, harder to inspect), crc32 (insufficient
  integrity for the directive's registry-integrity requirement), no checksum (unverifiable).
- **Consequences:** `sha2` added to kairo-core. Single-writer-per-file assumption documented.
- **Dependency note:** per Docs/KAIRO_CODE_RULES.md §3.5 this adds one new, widely-maintained,
  MIT/Apache dual-licensed crate with no transitive weight beyond digest primitives.


## ADR-0007 — Real managed packages acquire artifacts over local paths and HTTP(S)
- **Date:** 2026-11-11
- **Decision:** Package manifests carry name, version, description, dependencies (`name` or
  `name@version`), one artifact source (absolute local path / `file://` / `http(s)://`), a SHA-256
  checksum and a payload kind (`single_file` or `tar_gz`). Acquisition streams to the userspace
  tmp dir while hashing, capped at 512 MiB; extraction rejects absolute paths, `..` (zip-slip)
  and any links, caps unpacked size at 2 GiB, and preserves the executable bit on Unix. Install
  is transactional (version directory removed on failure); receipts live in
  `state/package-registry.json`; upgrades supersede receipts while keeping old files so rollback
  can restore them without re-downloading.
- **Context:** ADR-0005 required real installs; the registry-only stub (SEC-04) is replaced.
- **Alternatives:** tar-only without gz (less common), zip support (deferred, extra dependency),
  allowing package symlinks (rejected — untrusted links are an escape vector), no size caps
  (disk-exhaustion risk).
- **Consequences:** adds `tar`, `flate2`, `ureq` (rustls) to kairo-core — each the standard,
  maintained choice for its job. Dependency sets that cannot be ordered (cycles, missing deps)
  fail before any artifact is touched; artifact-level failures are reported per package in the
  response. HTTP acquisition is verified end-to-end by the env-gated `KAIRO_TEST_HTTP=1` test
  that runs against a local node server on Windows and Linux.


## ADR-0011 — Agent logging: stdout layer plus rotated file with retention pruning
- **Date:** 2026-11-12
- **Decision:** The agent composes a `tracing_subscriber::registry` with a stdout layer and —
  when `--log-dir` is set — a `tracing_appender::rolling::daily` file layer
  (`kairo-agent.log.<date>`, ANSI disabled, optional JSON lines via `--log-json`). The env
  filter is attached once as a global registry filter, not per layer, because per-layer filters
  pin their subscriber type and stop composing with further layers. Retention is a fixed policy:
  rotated files older than 14 days are deleted at boot and every 6 hours by a prune task tied
  to the logging guard's lifetime. Sessions get a `session_id` correlation span around the
  session loop; session ends log a coarse error classification (auth/transport/protocol/backend).
- **Context:** M8 required structured logs, rotation + retention and correlation IDs; logs must
  reach both an operator terminal and a file a log shipper can read, without a runtime
  configurable log framework.
- **Alternatives:** `tracing_subscriber::fmt()` with `Builder::rotation_size`-style custom
  appender (more code, no gain), log4rs (second logging framework), retention via
  logrotate/systemd (outside the agent's control, not verifiable cross-platform).
- **Consequences:** adds `tracing-appender` 0.2 to kairo-agent — the official companion crate of
  `tracing-subscriber`, same maintainers, MIT license, no transitive dependencies beyond the
  crossbeam channel it already brings. The `WorkerGuard` must live for the whole process or
  queued file events are dropped; it is held by a `LoggingGuard` returned from `logging::init`.
  Retention is 14 days by policy, not configuration — revisit only when an operator actually
  needs it (no speculative config).


## ADR-0012 — Reorient the product to Kairo OS: a streamed Linux desktop accessed from the browser
- **Status:** SUPERSEDED by ADR-0016 (2026-12-10)
- **Date:** 2026-11-20
- **Decision:** The product is a complete desktop operating environment running on an existing
  Linux machine (compositor, window management, workspaces, real applications, terminal,
  filesystem, notifications, audio, clipboard, settings, persistent sessions), delivered to a
  **browser** as the only required client. The existing crates are extended, not rewritten:
  agent/protocol/transport/session machinery, the managed userspace, and the end-4-derived web
  shell are the foundation (ADR-0004 continues to apply — extension over rewrite). The desktop
  experience is owned by Kairo and built on maintained upstream components; **ShojiWM is not a
  dependency**. Linux is the first implementation target; Windows is a separate native backend
  behind a shared trait family and is never faked; macOS stays explicitly unimplemented. This
  supersedes the "graphical-first design" line of MASTER_ROADMAP's out-of-scope list and narrows
  ADR-0004's "existing web behavior is preserved" to mean: the web client is the primary product
  surface; the Tauri shell remains as an optional distribution channel (it is load-bearing for
  the sidecar build and CI, not for the product's client requirements).
- **Context:** Owner directive (2026-11-20) to evolve Kairo from a remote-computing agent into a
  unified, remotely accessible operating environment. Inspection found: a tested X11 streaming
  path, a full desktop-shell UI already specified and built in `apps/kairo-web`
  (`Docs/ui/end4-*.md`), managed packages/services/config that can provision an environment, and
  a capability-report-shaped discovery crate — i.e. most substrate exists. Gaps (compositor
  orchestration, encode/decode, audio, clipboard, isolation, multi-session) are design topics of
  `engineering/KAIRO_OS.md`, not reasons to restart.
- **Alternatives:** Keep the dual-client agent-only platform (rejected — does not meet the
  product goal); full rewrite of client and agent around a new stack (rejected — discards
  tested code, violates ADR-0004); a simulated desktop in React (forbidden — the directive and
  this ADR require real remote execution).
- **Consequences:** New milestones M13+ in MASTER_ROADMAP.md; new ADRs for the desktop stack
  and isolation strategy; SECURITY_REVIEW gains desktop-session trust boundaries; ARCHITECTURE.md
  and README gain the OS framing; the web client's desktop-shell UI moves from "frontend not
  prioritized" to critical path (and needs its first tests). No completed milestone is reverted;
  M10–M12 engineering work remains in scope, re-scoped where the desktop changes the installer's
  and gate's requirements.


## ADR-0013 — Desktop stack: sway headless + wayvnc + agent WS bridge; noVNC client; phased encode
- **Status:** SUPERSEDED by ADR-0016 (2026-12-10)
- **Date:** 2026-11-20
- **Decision:** Each Kairo desktop session runs **sway** as a headless Wayland compositor
  (`WLR_BACKENDS=headless`, no seat/DRM/logind/root required, virtual outputs, XWayland for X11
  apps) with **wayvnc** bound to localhost (`--detached` + `wayvncctl` for attach/detach and
  viewer management). The agent bridges the RFB stream to the authenticated WebSocket
  (websockify-equivalent in Rust) and the React client embeds **noVNC**. Session control
  (workspaces, focus, layout, app mapping) goes through sway's i3-compatible IPC. Phased
  evolution: audio next (per-session PipeWire → Opus → WebRTC track), then video v2
  (wlr-screencopy → x264/openh264 encode in the agent → WebSocket → WebCodecs decode, with
  ZRLE as fallback), negotiated through the existing `StartGpuStreamRequest`/`SurfaceFrame`
  wire shapes. sway stays an unmodified upstream binary configured by generated Kairo state —
  no fork. The existing X11/x11rb backend remains a `DisplayProvider` for single-app streaming
  and non-wlroots hosts.
- **Context:** Verified 2026-11-20: sway 1.12 (MIT) and wayvnc 0.10.2 (ISC) are actively
  maintained; headless wlroots runs without root on every target distro; sway's IPC is the
  richest programmatic WM API available; H.264-in-RFB is unusable on GPU-less VPS (wayvnc's
  OpenH264 needs DRM-PRIME), so ZRLE/Tight is the v1 reality; WebCodecs VideoDecoder is ~95%
  browser support. Rejected: KDE krdp (headless unsupported), GNOME g-r-d (heavy, GDM-coupled,
  GPL if shipped), X11-only stacks (fail the Wayland requirement), Smithay custom compositor
  (deferred — weeks-to-months effort, revisit on trigger).
- **Alternatives:** Weston RDP backend (per-client sessions but weak automation); KasmVNC
  (capable but modified license and X11-only); Guacamole gateway (extra Java/daemon ops);
  RDP-with-IronRDP-WASM (immature web coverage ⚠︎).
- **Consequences:** No audio in v1 (RFB carries none) — audio is its own milestone; motion-heavy
  content on 2 vCPU is ZRLE-limited until video v2 lands; the supervisor must gain
  process-group/cgroup teardown before compositor sessions ship; media bytes must not ride the
  16 MiB framed protobuf layer — RFB passes as opaque binary WS messages under agent auth.


## ADR-0014 — Desktop sessions isolate in tiers: rootless podman → bwrap/systemd scope → shared scope
- **Date:** 2026-11-20
- **Decision:** Desktop-session isolation is chosen per host capability, never silently:
  **T1 rootless podman** (one container per session, compositor + apps + a per-session PipeWire
  inside) where unprivileged user namespaces work; **T0 systemd user scope + `setsid`** with a
  dedicated `XDG_RUNTIME_DIR` where they do not; **T2 rootful podman or per-session systemd
  scopes** (`MemoryMax`/`CPUQuota`, private tmpfs/shm, per-session UID) when the operator grants
  root — rootful podman (daemonless), never docker-group membership (root-equivalent). Every
  tier runs audio/IPC per-session (host sockets are never shared across sessions), the agent is
  hardened with landlock/seccomp and never runs as root, and all desktop stack components bind
  localhost — the agent is the only network listener. Nested VMs are rejected (nested virt is
  probed, essentially unavailable on VPS).
- **Context:** The capability report gates the choice: userns probes (`unshare -Ur`),
  `apparmor_restrict_unprivileged_userns` (Ubuntu 24.04 blocks rootless containers without a
  root-installed profile), cgroup v2 delegation (`Delegate=` on `user@.service`), kernel ≥ 5.13
  for native overlay (else fuse-overlayfs). This mirrors the industry pattern — KasmVNC, neko,
  Selkies and Coder envbox all run one container per desktop session.
- **Alternatives:** firejail (setuid history, no cgroup limits — rejected); systemd-nspawn
  (root tool, dominated by podman in T2); per-session VMs (impractical on VPS); no isolation
  (rejected — the session is a new untrusted surface and T0 must be labeled shared-privilege).
- **Consequences:** Provisioning plans that need root are discrete, enumerated, audited,
  approval-gated operations (SEC-11). Without delegation, memory limits are best-effort — the
  capability report must state that. Config generated for the session (compositor, autostart,
  portals) lives in the managed userspace so a session is reproducible from its document.


## ADR-0015 — Platform capabilities are a trait family with honest support tiers; no fake backends
- **Date:** 2026-11-20
- **Decision:** Host-facing capabilities are expressed as one trait family — `PlatformSystem`,
  `ProcessManager`, `FilesystemProvider`, `ServiceManager`, `PackageManager`, `DisplayProvider`,
  `InputProvider`, `AudioProvider`, `NetworkProvider`, `IsolationProvider`,
  `WindowManager` — implemented independently per platform (Linux first; Windows as a separate
  native backend; `RemoteGuiBackend` becomes the window-level view over
  `DisplayProvider + WindowManager`). Core never receives platform types. Every capability has a
  declared support tier (`Supported` / `Partial{limits}` / `Unavailable`) surfaced in the
  capability report; an unsupported capability returns an explicit unsupported error (the
  existing `UnsupportedPackageManager` pattern) — never a stub that pretends to work. Adapters
  detect read-only; mutation happens only through audited, approval-gated operations.
- **Context:** The pivot requires Windows to be architecturally supported without pretending it
  is implemented, and requires Linux platform differences (wlroots versions, init systems,
  isolation mechanics) to stay out of core. The existing bridge already proves the pattern
  (`PlatformAdapter` with capability-based selection, `CommandRunner` mock seam).
- **Alternatives:** One mega-trait (rejected — forces fake implementations of unrelated
  capabilities); build-tag/conditional compilation without traits (rejected — loses the mock
  seam and the capability report); implementing Windows by shimming Linux tools (forbidden).
- **Consequences:** New trait surface lives with `kairo-bridge` until size justifies a split
  crate; the capability report becomes part of `SystemProfile` (versioned protobuf); the
  TEST_MATRIX gains a per-trait platform matrix so "partial" claims stay honest.

## ADR-0016 — Mobile-first Android client (Kotlin + Compose + Material 3), X11-first encoded streaming, UniFFI CI gate, and mandatory Phase 1 security blockers
- **Date:** 2026-12-10
- **Supersedes:** ADR-0012 (browser-first / Tauri-coupled direction) and ADR-0013 (sway + wayvnc + noVNC v1 stack).
- **Preserves:** Existing Rust backend/protocol/transport crates (`ADR-0004`), `M0–M9` foundations, `ADR-0014` isolation tier model, and `ADR-0015` platform trait family.
- **Decision:**
  1. **Primary Client Foundation:** Build **Kairo Mobile** and **Kairo OS** as a native Android application (`apps/kairo-android`, targeting Snapdragon 662 / 4 GB RAM, `minSdk = 29`, `targetSdk = 35`) using **Kotlin + Jetpack Compose + Material 3** and selective **Lawnchair / AOSP Launcher3** UX patterns (without pulling heavy AOSP `Quickstep` privileged dependencies).
  2. **Frozen Legacy Clients:** Freeze `apps/kairo-web`, `packages/kairo-runtime`, and `apps/kairo-desktop` without deleting them; exclude `apps/kairo-desktop/src-tauri` from root `Cargo.toml` so clean workspace builds and CI do not require desktop WebKit libraries or a pre-built sidecar binary.
  3. **FFI Gate:** Validate **UniFFI** + `cargo-ndk` (`arm64-v8a`) cross-compilation in GitHub Actions CI (Phase 1 spike) *before* committing to extensive FFI bindings.
  4. **Graphics Evolution:** Improve the existing `apps/kairo-agent/src/gui/x11.rs` (`Xvfb`) backend first (encoded H.264 stream, dynamic surface resize/DPI/orientation, Android IME/touch injection) before attempting a full Wayland compositor replacement (Phase 5). Encoded streaming must use **codec-aware GOP buffering and IDR keyframe recovery** rather than blindly dropping dependent frames.
  5. **Secure SSH Onboarding:** Initial VPS provisioning over SSH must execute real installation/enrollment commands with explicit user permission and strict SSH host key verification (replacing the fake `BootScreen` / local `IndexedDB` fallback in `kairo-web`).
  6. **Mandatory Security Gate:** Do not expose `kairo-agent` publicly until all Phase 1 security blockers in `SECURITY_REVIEW.md` (token logging, TLS listener, token expiry/revocation, `OperationLevel::Read` auth, `KairoCore::fs()` routing in `session.rs`, output bounds, process-group teardown) are resolved.
- **Consequences:** All heavy Rust and Android APK builds run in free-tier GitHub Actions (`ubuntu-latest`), keeping development feasible solely from an Android smartphone and storage-constrained remote boxes.
