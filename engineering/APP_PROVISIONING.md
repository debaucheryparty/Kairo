# Automatic host-app setup per OS image

An iOS app in Kairo is a real host window. Safari is Firefox or Chromium,
Notes is `gedit`, Calculator is `gnome-calculator`. That is the point of the
hybrid design, but it also means a fresh OS image on a bare VPS has nine icons
and no programs behind four of them.

Before this, the user had to open Settings and `apt install` each app by hand —
once per new image, per host. The image now declares what it needs, and the
agent installs the missing packages itself.

## The declaration

`OsImageBundle.app_requirements` is a list of `OsAppRequirement` entries:

```json
"app_requirements": [
  {
    "app_id": "safari",
    "native_screen_id": "safari",
    "packages": ["firefox-esr", "chromium", "firefox"]
  }
]
```

- `app_id` must name a system app in the same image. A typo cannot silently
  install nothing.
- `packages` is preference order, at most eight entries. Different distributions
  name the same program differently, so an image can list Debian's package first
  and Ubuntu's second.
- The field is `#[serde(default)]`, so images published before it still parse.

The default image declares four: Safari → a browser, Notes → a text editor,
Calculator → a calculator, Activity → a system monitor. Files and Terminal are
not listed: Files is served over the protocol and Terminal is a PTY on the host,
so neither needs a desktop package.

## The reconciliation

`Opcode::EnsureApps = 85`, `EnsureAppsRequest/Response` in `app.proto`.

1. The client calls `ensureApps([])` once per image revision, from
   `refreshCatalogAndImage()` in the background. An empty list means every
   declared app; a non-empty list restricts the work.
2. The agent reads the active image and filters its requirements.
3. `PackageApi::ensure_apps` lists installed host packages and runs the pure
   `plan_app_provisions` step: an already-installed candidate satisfies the
   requirement with no network access, otherwise the candidates are tried in
   declared order.
4. Each attempt goes through `PackageApi::install`, so the same privileged
   authorization and audit record as a manual install apply. One app failing
   never aborts the others.
5. Every app gets a result (`already_installed`, `installed`, `unavailable`,
   `failed`) with the package manager's own message. The client refreshes the
   app catalog if anything was installed, and shows the counts in a Home banner
   only when work happened or something failed — an image that was already
   complete produces no banner.

`ensure_image_apps` serializes reconciles behind a mutex and runs the installs
on `spawn_blocking`: package managers take minutes, and neither two sessions nor
an async worker should be stuck behind `apt`. The session handler spawns the
work and sends the reply when it finishes, so window input and frame forwarding
keep running during an install.

## Permissions and honest failure

A host install needs `OperationLevel::Privileged` (elevated agent or confirmed
sudo). If the agent is neither, every result says `failed` with the host's
permission message — the client does not pretend the apps arrived. If no
supported package manager is detected, the response says so before trying.
If the host has no network, the package manager's error is passed through
verbatim.

The `FFI` call uses a 15-minute timeout (`APP_PROVISION_TIMEOUT`) instead of the
15-second default, because the reply arrives only after the whole declared set is
reconciled.

## What this is not

- **Not an app store and not per-OS APKs.** The client never downloads an
  Android package per image. Apps are the host distribution's packages, run on
  the host, and streamed as windows. Nothing about the phone's own system
  changes.
- **Not a substitute for the distro.** The image lists package names that exist
  in the host's repositories; it cannot conjure a package the distribution does
  not ship.
- **Not verified against live apt in CI.** The tests cover the plan, the default
  image declaration and the wire opcode; a real install needs a network and
  elevation, which the test host does not have.

## Verification

- `cargo test -p kairo-core --lib package::tests` — preference order, installed
  detection (case-insensitive), one package not satisfying another app, and the
  default image declaring all four host-backed apps.
- `cargo test -p kairo-protocol --lib message::tests::surface_opcodes_roundtrip`
  — opcode 85 round-trips and does not collide with the surface or GPU blocks.
- `./gradlew :app:compileDebugKotlin` and `:app:assembleDebug` — the record,
  the repository call and the Home banner compile into the APK.
