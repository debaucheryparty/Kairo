# Surface previews (switcher / recents cards)

A card for a running window has to show that window. Until this RPC existed the
client only had the *last streamed frame*, so every card except the one the user
had just been watching said `NO FRAME` — an honest label, but useless.

## Why a stream is not the answer

`AppManager::session_streams` keeps a single `active_surface` per session and
only frames for that surface are put on the wire (`app_manager.rs`). Streaming
every window just to fill a thin strip of thumbnails would multiply bandwidth
and encoding cost by the number of open windows, on a host that may be a
one-core VPS. H.264 would make it worse: the client cannot decode an Annex-B
stream today, so a stream-based preview would still render nothing.

So the client asks for **one still**, on demand, when a card appears.

## Wire contract

`Opcode::SurfaceSnapshot = 84` in `crates/kairo-protocol/src/message.rs`.
Messages live in `proto/kairo/v1/app.proto`:

```proto
message SnapshotSurfaceRequest {
  string surface_id = 1;
  uint32 max_dimension = 2;   // longest edge in px, 0 = native
}

message SnapshotSurfaceResponse {
  bool success = 1;
  bytes rgba = 2;             // raw RGBA8, row-major, top-down
  uint32 width = 3;
  uint32 height = 4;
  string error = 5;           // why it failed, shown to the user
}
```

Raw RGBA rather than PNG: the live-frame path already produces and decodes
`raw_rgba`, so a still reuses the exact same decoder on the client instead of
adding an image codec to either side. A proxy keeps the payload sane.

## Host side

- `RemoteGuiBackend::snapshot_surface` has a default implementation that returns
  `GuiError::CapabilityUnavailable`. A backend that cannot read back a window
  says so; it must never return a blank image.
- X11: `capture_window_snapshot` runs one `XGetImage` on the X11 thread, converts
  BGRA to RGBA, then box-filters down to `max_dimension`. It does not require the
  surface to be active, which is the entire point.
- `AppManager::snapshot_surface` authorizes the caller against the surface owner
  first, then clamps `max_dimension` to `16..=1024` so one card cannot ask for a
  30 MB response.
- The X11 command carries a `oneshot` reply channel and the caller waits at most
  5 s: a stuck capture fails the card instead of hanging the switcher.

## Client side

- `KairoRepository.snapshotSurface(surfaceId, maxDimension = 480u)` returns
  `FfiSurfaceSnapshot?` (`success`, `width`, `height`, `rgba`, `error`).
- `AppSwitcherScreen` and `KairoRecentsActivity` try the cached live frame first
  and fall back to this call. Recents labels the result `SNAPSHOT`, so a still is
  never presented as a live stream.
- Wayland currently answers `CapabilityUnavailable`, so cards there fall back to
  the icon.

## Verification

- `apps/kairo-agent/tests/remote_surface_test.rs::test_x11_snapshot_surface_returns_downscaled_window`
  starts Xvfb, launches `xterm`, and asserts: non-zero dimensions, the requested
  cap is respected, `rgba.len() == width * height * 4`, at least one non-black
  pixel, native size ≥ capped size, and an error for an unknown surface.
- `gui::x11::snapshot_tests` covers the box filter (block means, no upscaling,
  long-edge cap).
