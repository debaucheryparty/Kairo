use kairo_bridge::{
    AdapterSupportState, BridgeError, DisplayFrame, InputEvent, MockCommandRunner, PlatformAdapter,
    PointerButton, WheelAxis, WindowsPlatformAdapter,
    windows::{
        capture::parse_capture_frame,
        input::{SendInputEvent, marshal_input},
    },
};
use std::sync::Arc;

fn bitmap(height: i32) -> Vec<u8> {
    let mut bmp = vec![0; 54];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&62_u32.to_le_bytes());
    bmp[10] = 54;
    bmp[14] = 40;
    bmp[18] = 1;
    bmp[22..26].copy_from_slice(&height.to_le_bytes());
    bmp[26] = 1;
    bmp[28] = 24;
    bmp.extend([1, 2, 3, 0xff, 4, 5, 6, 0xff]);
    bmp
}

#[test]
fn frame_preserves_colors_orientation_and_discards_padding() -> Result<(), BridgeError> {
    assert_eq!(
        parse_capture_frame(&bitmap(2))?,
        DisplayFrame {
            width: 1,
            height: 2,
            rgb: vec![6, 5, 4, 3, 2, 1],
        }
    );
    assert_eq!(parse_capture_frame(&bitmap(-2))?.rgb, [3, 2, 1, 6, 5, 4]);
    Ok(())
}

#[test]
fn malformed_frames_are_rejected_before_pixel_allocation() {
    let bmp = bitmap(2);
    for length in 0..bmp.len() {
        assert!(matches!(
            parse_capture_frame(&bmp[..length]),
            Err(BridgeError::ExecutionFailed(_))
        ));
    }
    for (offset, value) in [
        (0, 0),
        (2, 255),
        (10, 12),
        (14, 0),
        (18, 0),
        (21, 255),
        (22, 0),
        (25, 128),
        (26, 2),
        (28, 32),
        (30, 1),
        (34, 42),
    ] {
        let mut invalid = bmp.clone();
        invalid[offset] = value;
        assert!(
            matches!(
                parse_capture_frame(&invalid),
                Err(BridgeError::ExecutionFailed(_))
            ),
            "offset {offset}"
        );
    }
}

#[test]
fn keys_preserve_press_release_and_extended_flags() -> Result<(), BridgeError> {
    for (usage, pressed, vk, flags) in [
        (0x04, true, 0x41, 0),
        (0x1d, false, 0x5a, 2),
        (0x27, true, 0x30, 0),
        (0x52, false, 0x26, 3),
        (0x58, true, 0x0d, 1),
        (0xe4, false, 0xa3, 3),
    ] {
        assert_eq!(
            marshal_input(InputEvent::Key { usage, pressed })?,
            SendInputEvent::Keyboard { vk, flags }
        );
    }
    assert!(matches!(
        marshal_input(InputEvent::Key {
            usage: 0xffff,
            pressed: true
        }),
        Err(BridgeError::Unsupported(_))
    ));
    Ok(())
}

#[test]
fn pointer_motion_and_button_transitions_match_mouseinput() -> Result<(), BridgeError> {
    assert_eq!(
        marshal_input(InputEvent::PointerMove { dx: -8, dy: 9 })?,
        SendInputEvent::Mouse {
            dx: -8,
            dy: 9,
            data: 0,
            flags: 1
        }
    );
    for (button, down, up) in [
        (PointerButton::Left, 2, 4),
        (PointerButton::Right, 8, 16),
        (PointerButton::Middle, 32, 64),
    ] {
        for (pressed, flags) in [(true, down), (false, up)] {
            assert_eq!(
                marshal_input(InputEvent::PointerButton { button, pressed })?,
                SendInputEvent::Mouse {
                    dx: 0,
                    dy: 0,
                    data: 0,
                    flags
                }
            );
        }
    }
    Ok(())
}

#[test]
fn wheel_steps_preserve_sign_axis_and_reject_overflow() -> Result<(), BridgeError> {
    for (axis, steps, data, flags) in [
        (WheelAxis::Vertical, -1, -120, 0x0800),
        (WheelAxis::Horizontal, 2, 240, 0x1000),
    ] {
        assert_eq!(
            marshal_input(InputEvent::Wheel { axis, steps })?,
            SendInputEvent::Mouse {
                dx: 0,
                dy: 0,
                data,
                flags
            }
        );
    }
    assert!(matches!(
        marshal_input(InputEvent::Wheel {
            axis: WheelAxis::Vertical,
            steps: i32::MIN
        }),
        Err(BridgeError::ExecutionFailed(_))
    ));
    Ok(())
}

#[test]
fn inaccessible_desktop_reports_unavailable_and_rejects_operations() -> Result<(), BridgeError> {
    let runner = Arc::new(MockCommandRunner::new());
    runner.set_response("powershell.exe", "-NoProfile", 42, b"", b"");
    let adapter = WindowsPlatformAdapter::with_runner(runner, false);
    let caps = adapter.display_capabilities();
    assert!(
        matches!(caps.capture, AdapterSupportState::Unavailable {reason} if !reason.is_empty())
    );
    assert!(matches!(caps.input, AdapterSupportState::Unavailable {reason} if !reason.is_empty()));
    let capture = adapter
        .display_capture()
        .ok_or_else(|| BridgeError::Unsupported("missing capture ops".into()))?;
    let input = adapter
        .input_injection()
        .ok_or_else(|| BridgeError::Unsupported("missing input ops".into()))?;
    assert!(matches!(
        capture.capture_frame(),
        Err(BridgeError::Unsupported(_))
    ));
    assert!(matches!(
        input.inject(InputEvent::PointerMove { dx: 1, dy: 1 }),
        Err(BridgeError::Unsupported(_))
    ));
    Ok(())
}

#[cfg(windows)]
#[test]
fn accessible_session_reports_partial_support() {
    let runner = Arc::new(MockCommandRunner::new());
    runner.set_response("powershell.exe", "-NoProfile", 0, b"ready", b"");
    let adapter = WindowsPlatformAdapter::with_runner(runner, false);
    let caps = adapter.display_capabilities();
    assert!(matches!(caps.capture, AdapterSupportState::Partial {reason} if !reason.is_empty()));
    assert!(matches!(caps.input, AdapterSupportState::Partial {reason} if !reason.is_empty()));
}

#[cfg(windows)]
#[test]
#[ignore = "requires an interactive Windows desktop and reads one real frame"]
fn interactive_windows_snapshot() -> Result<(), BridgeError> {
    let adapter =
        WindowsPlatformAdapter::with_runner(Arc::new(kairo_bridge::RealCommandRunner), false);
    let frame = adapter
        .display_capture()
        .ok_or_else(|| BridgeError::Unsupported("missing capture ops".into()))?
        .capture_frame()?;
    assert!(frame.width > 0 && frame.height > 0);
    assert_eq!(
        frame.rgb.len() as u64,
        u64::from(frame.width) * u64::from(frame.height) * 3
    );
    Ok(())
}
