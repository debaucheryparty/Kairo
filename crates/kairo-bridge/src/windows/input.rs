//! USB HID keyboard usages and pointer events translated to Win32 INPUT.

use super::WindowsDesktop;
use crate::{BridgeError, InputEvent, InputInjectionOps, PointerButton, WheelAxis};

/// Numeric Win32 fields. Wheel data retains its signed two's-complement value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendInputEvent {
    Keyboard {
        vk: u16,
        flags: u32,
    },
    Mouse {
        dx: i32,
        dy: i32,
        data: i32,
        flags: u32,
    },
}

/// Translate the common physical keys on a US keyboard into virtual keys.
/// The extended flag distinguishes, e.g., keypad Enter and right Ctrl.
fn virtual_key(usage: u16) -> Result<(u16, bool), BridgeError> {
    let key = match usage {
        0x04..=0x1d => (0x41 + usage - 0x04, false),
        0x1e..=0x26 => (0x31 + usage - 0x1e, false),
        0x27 => (0x30, false),
        0x28 => (0x0d, false),
        0x29 => (0x1b, false),
        0x2a => (0x08, false),
        0x2b => (0x09, false),
        0x2c => (0x20, false),
        0x2d..=0x31 => (
            [0xbd, 0xbb, 0xdb, 0xdd, 0xdc][usize::from(usage - 0x2d)],
            false,
        ),
        0x33..=0x38 => (
            [0xba, 0xde, 0xc0, 0xbc, 0xbe, 0xbf][usize::from(usage - 0x33)],
            false,
        ),
        0x39 => (0x14, false),
        0x3a..=0x45 => (0x70 + usage - 0x3a, false),
        0x49..=0x52 => (
            [0x2d, 0x24, 0x21, 0x2e, 0x23, 0x22, 0x27, 0x25, 0x28, 0x26][usize::from(usage - 0x49)],
            true,
        ),
        0x58 => (0x0d, true),
        0xe0 => (0xa2, false),
        0xe1 => (0xa0, false),
        0xe2 => (0xa4, false),
        0xe3 => (0x5b, true),
        0xe4 => (0xa3, true),
        0xe5 => (0xa1, false),
        0xe6 => (0xa5, true),
        0xe7 => (0x5c, true),
        _ => {
            return Err(BridgeError::Unsupported(format!(
                "unsupported keyboard usage {usage:#06x}"
            )));
        }
    };
    Ok(key)
}

pub fn marshal_input(event: InputEvent) -> Result<SendInputEvent, BridgeError> {
    let mouse = |dx, dy, data, flags| SendInputEvent::Mouse {
        dx,
        dy,
        data,
        flags,
    };
    Ok(match event {
        InputEvent::Key { usage, pressed } => {
            let (vk, extended) = virtual_key(usage)?;
            let flags = u32::from(extended) | if pressed { 0 } else { 2 }; // KEYEVENTF_KEYUP
            SendInputEvent::Keyboard { vk, flags }
        }
        InputEvent::PointerMove { dx, dy } => mouse(dx, dy, 0, 1),
        InputEvent::PointerButton { button, pressed } => {
            let down = match button {
                PointerButton::Left => 2,
                PointerButton::Right => 8,
                PointerButton::Middle => 32,
            };
            mouse(0, 0, 0, if pressed { down } else { down << 1 })
        }
        InputEvent::Wheel { axis, steps } => {
            let data = steps.checked_mul(120).ok_or_else(|| {
                BridgeError::ExecutionFailed("wheel delta exceeds Win32 input range".into())
            })?;
            let flag = match axis {
                WheelAxis::Vertical => 0x0800,
                WheelAxis::Horizontal => 0x1000,
            };
            mouse(0, 0, data, flag)
        }
    })
}

const SEND_INPUT: &str = r#"
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class KairoInput {
    [StructLayout(LayoutKind.Sequential)]
    public struct Mouse {
        public int dx, dy, data;
        public uint flags, time;
        public UIntPtr extra;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct Key {
        public ushort vk, scan;
        public uint flags, time;
        public UIntPtr extra;
    }
    [StructLayout(LayoutKind.Explicit)]
    public struct Payload {
        [FieldOffset(0)] public Mouse mouse;
        [FieldOffset(0)] public Key key;
    }
    [StructLayout(LayoutKind.Sequential)]
    public struct Input { public uint type; public Payload payload; }
    [DllImport("user32.dll", SetLastError=true)]
    static extern uint SendInput(uint count, Input[] inputs, int size);

    public static void Inject(uint kind, ushort vk, uint flags, int dx, int dy, int data) {
        Input input = new Input();
        input.type = kind;
        if (kind == 1) {
            input.payload.key.vk = vk;
            input.payload.key.flags = flags;
        } else {
            input.payload.mouse.dx = dx;
            input.payload.mouse.dy = dy;
            input.payload.mouse.data = data;
            input.payload.mouse.flags = flags;
        }
        if (SendInput(1, new Input[] { input }, Marshal.SizeOf(typeof(Input))) != 1) {
            int error = Marshal.GetLastWin32Error();
            throw new Exception("SendInput returned zero; Win32 error " + error);
        }
    }
}
'@
[KairoInput]::Inject($env:KAIRO_KIND, $env:KAIRO_VK, $env:KAIRO_FLAGS, $env:KAIRO_DX, $env:KAIRO_DY, $env:KAIRO_DATA)
[Console]::Write('sent')
"#;

impl InputInjectionOps for WindowsDesktop {
    fn inject(&self, event: InputEvent) -> Result<(), BridgeError> {
        let (kind, vk, flags, dx, dy, data) = match marshal_input(event)? {
            SendInputEvent::Keyboard { vk, flags } => ("1", vk, flags, 0, 0, 0),
            SendInputEvent::Mouse {
                dx,
                dy,
                data,
                flags,
            } => ("0", 0, flags, dx, dy, data),
        };
        let output = self.run(
            SEND_INPUT,
            &[
                ("KAIRO_KIND", kind),
                ("KAIRO_VK", &vk.to_string()),
                ("KAIRO_FLAGS", &flags.to_string()),
                ("KAIRO_DX", &dx.to_string()),
                ("KAIRO_DY", &dy.to_string()),
                ("KAIRO_DATA", &data.to_string()),
            ],
        )?;
        if output.stdout == b"sent" {
            Ok(())
        } else {
            Err(BridgeError::ExecutionFailed(
                "missing SendInput acknowledgment".into(),
            ))
        }
    }
}
