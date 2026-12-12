# Windows desktop adapter

A Windows system profile selects `WindowsPlatformAdapter::with_runner`. Call
`display_capabilities()` to check the current session, then match
on the optional backends returned by `display_capture()` and
`input_injection()`. Their operations are `capture_frame()` and `inject(event)`. The existing service,
package and process interfaces keep their original signatures. Adapters that
use the default desktop methods report `Unavailable` and return `None`.

## Host setup

Run the bridge from the signed-in user's interactive Windows desktop with an
attached monitor. Make Windows PowerShell (`powershell.exe`) available on
`PATH`. The scripts use Windows Forms, System.Drawing and the ability to
compile fixed C# declarations with `Add-Type`. For GPU capture, also put a
Windows FFmpeg build with the desired filters on `PATH`. Check which filters
your build includes in PowerShell.

```powershell
Get-Command powershell.exe
ffmpeg.exe -hide_banner -filters | Select-String 'gfxcapture|ddagrab'
```

The read-only readiness probe checks interactive status, session ID, access
to the input desktop and monitor count. A usable session reports `Partial`
for snapshots and input. The reason on each field describes the supported
subset. A non-Windows host, session zero or inaccessible desktop yields
`Unavailable`. A session change between the probe and an operation can still
cause that operation to fail.

## Capture

| Attempt | Implementation | Display |
| --- | --- | --- |
| 1 | FFmpeg `gfxcapture` using Windows Graphics Capture | Monitor index 0 |
| 2 | FFmpeg `ddagrab` using DXGI Desktop Duplication | DXGI output index 0 |
| 3 | PowerShell calling `Graphics.CopyFromScreen` through System.Drawing | Primary monitor |

Both GPU sources download one D3D11 frame and encode it as a 24-bit BMP. A
missing FFmpeg binary goes directly to GDI. GPU command failures, timeouts
and successful exits without an output file advance to the next attempt.
Each GPU attempt has a five-second timeout. [FFmpeg capture filters](https://ffmpeg.org/ffmpeg-filters.html#ddagrab)

Each request owns a temporary directory and a distinct file per attempt.
This keeps frame data out of the command runner's stdout pipe. The decoder
checks the header, dimensions, padded row size and payload length against a
128 MiB file limit. It returns tightly packed, top-down RGB24 pixels with the
width and height. A malformed frame returns `BridgeError::ExecutionFailed`.
The directory is cleaned up when the request returns. This interface delivers
one snapshot per call and selects the display according to the table above.

## Input

The bridge maps common USB HID keyboard-page usages to US virtual keys,
including release and extended-key flags. It supports relative motion,
left/middle/right button transitions and signed vertical/horizontal wheel
steps. Each wheel step maps to 120 native units. An unknown key usage returns
`Unsupported`. An overflowing wheel delta returns `ExecutionFailed` before
the runner starts. [Win32 mouse input](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-mouseinput)

One call launches one PowerShell process. The fixed script receives validated
numeric fields through the environment. Its C# interop declarations use a
native-aligned keyboard/mouse union, pointer-sized extra information and
`Marshal.SizeOf` for the Win32 `INPUT` size. Rust accepts success only after
the child observes one inserted event and acknowledges it. Win32 integrity
restrictions apply. A zero return carries the available Win32 error, which can
be zero even when injection failed. [Microsoft SendInput reference](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)

## Verification

Linux tests exercised frame parsing, event marshaling, provider selection,
fallback order, validated environment fields, missing acknowledgments and
typed session errors. The bridge and test targets also passed a compile check
for `x86_64-pc-windows-gnu`. Live capture and input on a Windows desktop
remain unverified.

The Windows-only snapshot smoke test reads one real frame, checks its dimensions
and buffer length, and discards it. Run it from an interactive Windows session.

```powershell
cargo test -p kairo-bridge --test windows_native_test interactive_windows_snapshot -- --ignored --exact
```
