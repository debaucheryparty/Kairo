#![allow(clippy::unwrap_used, clippy::expect_used, clippy::collapsible_if)]

use kairo_agent::gui::encoder::{
    contains_idr_keyframe, is_ffmpeg_x264_available, parse_annex_b_nal_types,
};
use kairo_agent::{
    GuiInputEvent, RemoteGuiBackend, StreamCodec, SurfaceLifecycleState, X11Backend,
};
use std::sync::OnceLock;
use std::time::Duration;

/// Every test here starts a real Xvfb plus a window manager, and Cargo runs test
/// functions in parallel threads. Two X servers coming up at once make each
/// other's clients fail to map, so the first-frame waits time out. Serialize on
/// a process-wide guard instead of forcing runners to pass `--test-threads=1`.
fn x11_test_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Prints what the backend actually believes when a wait times out.
///
/// A bare "timed out" says nothing about whether the application never mapped,
/// mapped unmanaged, or mapped and was rejected. Without this dump a failing run
/// costs an hour of guessing.
async fn dump_backend_state(backend: &X11Backend, label: &str) {
    let surfaces = backend.list_surfaces().await;
    let procs = backend.list_processes().await;
    eprintln!(
        "[{label}] surfaces={} processes={}",
        surfaces.len(),
        procs.len()
    );
    for surface in &surfaces {
        eprintln!(
            "  surface id={} app={} {}x{} at ({}, {}) title={:?} pid={:?}",
            surface.surface_id,
            surface.app_id,
            surface.width,
            surface.height,
            surface.x,
            surface.y,
            surface.title,
            surface.pid,
        );
    }
    for proc in &procs {
        eprintln!(
            "  process pid={} app={} state={} exit={:?} surfaces={:?}",
            proc.pid, proc.app_id, proc.state, proc.exit_code, proc.surface_ids
        );
        let environ = std::fs::read(format!("/proc/{}/environ", proc.pid)).unwrap_or_default();
        let display = environ
            .split(|byte| *byte == 0)
            .find(|entry| entry.starts_with(b"DISPLAY="))
            .map(|entry| String::from_utf8_lossy(&entry[8..]).to_string());
        eprintln!("    alive display={display:?}");
    }
}

#[tokio::test]
async fn test_x11_remote_surface_pipeline_end_to_end() {
    let _serial = x11_test_lock().lock().await;
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_test_writer()
        .try_init();
    // Let Xvfb allocate a free display. Pinning :150-:153 made these tests kill
    // each other: a previous run's stale socket is adopted as a live display, and
    // Xvfb then fails to start, so the test waits forever on a dead server.
    let backend = X11Backend::new(None);

    // 1. Start the X11 Backend
    if let Err(e) = backend.start().await {
        eprintln!("Skipping X11 test (Xvfb unavailable: {e:?})");
        return;
    }

    let mut frame_rx = backend.subscribe_frames();
    let mut lifecycle_rx = backend.subscribe_lifecycle();

    // 2. Spawn a real X11 application: xterm
    let pid = backend
        .spawn_app(
            "xterm",
            "xterm",
            &["-geometry".to_string(), "80x24".to_string()],
            "",
        )
        .await
        .expect("Failed to spawn xterm");
    assert!(pid > 0, "PID should be positive");

    // 3. Verify Surface Creation Lifecycle
    let notif = match tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(n) = lifecycle_rx.recv().await {
                if n.state == SurfaceLifecycleState::Created {
                    return n;
                }
            }
        }
    })
    .await
    {
        Ok(notif) => notif,
        Err(error) => {
            dump_backend_state(&backend, "e2e: Created timeout").await;
            panic!("Timed out waiting for surface Created event: {error:?}");
        }
    };

    let surface_id = notif.surface.surface_id.clone();
    assert!(surface_id.starts_with("x11-win-0x"));
    assert!(notif.surface.width > 0);
    assert!(notif.surface.height > 0);

    // 4. Verify Damage Updates (Partial dirty rectangles with raw_bgra)
    let initial_frame = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for initial damage frame");

    assert!(initial_frame.codec == "raw_rgba" || initial_frame.codec == "raw_bgra");
    assert!(initial_frame.width > 0);
    assert!(initial_frame.height > 0);
    assert!(initial_frame.timestamp_us > 0);
    assert!(!initial_frame.data.is_empty());

    // 5. Verify Direct XTest Keyboard Input
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::KeyDown {
                key: "x".to_string(),
                code: "".to_string(),
            },
        )
        .await
        .expect("Failed to send keydown");

    backend
        .send_input(
            &surface_id,
            GuiInputEvent::KeyUp {
                key: "x".to_string(),
                code: "".to_string(),
            },
        )
        .await
        .expect("Failed to send keyup");

    // 6. Verify Damage update produced by typed character
    let typed_frame = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for damage frame after typing");

    assert!(typed_frame.codec == "raw_rgba" || typed_frame.codec == "raw_bgra");
    assert!(typed_frame.sequence > initial_frame.sequence);
    assert!(typed_frame.timestamp_us >= initial_frame.timestamp_us);

    // 7. Verify Configure (Move / Resize)
    backend
        .configure_surface(&surface_id, 80, 80, 700, 500)
        .await
        .expect("Failed to configure surface");

    // 8. Verify Focus
    backend
        .focus_surface(&surface_id)
        .await
        .expect("Failed to focus surface");

    // 9. Verify Destruction
    let closed = backend
        .close_surface(&surface_id)
        .await
        .expect("Failed to close surface");
    assert!(closed, "Surface should be closed successfully");
}

#[tokio::test]
async fn test_generic_process_lifecycle_and_association() {
    let _serial = x11_test_lock().lock().await;
    let backend = X11Backend::new(None);
    if let Err(e) = backend.start().await {
        eprintln!("Skipping X11 test (Xvfb unavailable: {e:?})");
        return;
    }

    let mut lifecycle_rx = backend.subscribe_lifecycle();

    // 1. Spawn independent process
    let pid1 = backend
        .spawn_app(
            "xterm",
            "xterm",
            &["-geometry".to_string(), "60x20".to_string()],
            "",
        )
        .await
        .expect("Failed to spawn xterm");
    assert!(pid1 > 0);

    // 2. Wait for surface creation
    let notif = match tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(n) = lifecycle_rx.recv().await {
                if n.state == SurfaceLifecycleState::Created {
                    return n;
                }
            }
        }
    })
    .await
    {
        Ok(notif) => notif,
        Err(error) => {
            dump_backend_state(&backend, "lifecycle: Created timeout").await;
            panic!("Timed out waiting for surface Created event: {error:?}");
        }
    };

    let surface_id = notif.surface.surface_id.clone();
    assert!(surface_id.starts_with("x11-win-0x"));

    // 3. Verify process tracking & association in list_processes()
    let procs = backend.list_processes().await;
    let proc = procs
        .iter()
        .find(|p| p.pid == pid1)
        .expect("Process should be tracked");
    assert_eq!(proc.app_id, "xterm");
    assert_eq!(proc.state, "running");
    assert!(
        proc.surface_ids.contains(&surface_id),
        "Process should be associated with surface"
    );

    // 4. Test process reuse: launching existing app should reuse PID and focus surface
    let pid2 = backend
        .spawn_app("xterm", "xterm", &[], "")
        .await
        .expect("Failed to reuse app");
    assert_eq!(
        pid1, pid2,
        "Single instance policy should reuse existing PID"
    );

    // 5. Clean up surface
    let _ = backend.close_surface(&surface_id).await;
}

#[tokio::test]
async fn test_latency_measurements() {
    let _serial = x11_test_lock().lock().await;
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_test_writer()
        .try_init();
    let backend = X11Backend::new(None);
    if let Err(e) = backend.start().await {
        eprintln!("Skipping X11 test (Xvfb unavailable: {e:?})");
        return;
    }

    let mut frame_rx = backend.subscribe_frames();
    let mut lifecycle_rx = backend.subscribe_lifecycle();

    // 1. New application / tab spawn -> first frame
    let t_spawn_start = std::time::Instant::now();
    let _pid = backend
        .spawn_app(
            "xterm",
            "xterm",
            &["-geometry".to_string(), "80x24".to_string()],
            "",
        )
        .await
        .expect("Failed to spawn app");

    let notif = match tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(n) = lifecycle_rx.recv().await {
                if n.state == SurfaceLifecycleState::Created {
                    return n;
                }
            }
        }
    })
    .await
    {
        Ok(notif) => notif,
        Err(error) => {
            dump_backend_state(&backend, "latency: Created timeout").await;
            panic!("Timed out waiting for surface Created event: {error:?}");
        }
    };

    let surface_id = notif.surface.surface_id.clone();
    let t_surface_created = t_spawn_start.elapsed();

    let initial_frame = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for initial frame");

    let t_first_frame = t_spawn_start.elapsed();
    println!("=== LATENCY MEASUREMENT REPORT ===");
    println!("1. First Frame & Spawn:");
    println!("   Surface Created: {:?}", t_surface_created);
    println!("   First Frame Received: {:?}", t_first_frame);
    println!(
        "   First Frame Dimensions: {}x{}",
        initial_frame.width, initial_frame.height
    );
    println!(
        "   First Frame Payload Size: {} bytes",
        initial_frame.data.len()
    );

    // 2. Single Keypress Latency (KeyDown -> Damage Frame)
    let t_key_start = std::time::Instant::now();
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::KeyDown {
                key: "a".to_string(),
                code: "".to_string(),
            },
        )
        .await
        .expect("send keydown");
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::KeyUp {
                key: "a".to_string(),
                code: "".to_string(),
            },
        )
        .await
        .expect("send keyup");

    let key_frame = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id && f.sequence > initial_frame.sequence {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for damage after single keypress");

    let t_key_damage = t_key_start.elapsed();
    println!("2. Single Keypress:");
    println!("   Input -> Damage Frame: {:?}", t_key_damage);
    println!(
        "   Dirty Rect: {}x{} at ({}, {})",
        key_frame.width, key_frame.height, key_frame.x, key_frame.y
    );
    println!(
        "   Dirty Frame Payload Size: {} bytes",
        key_frame.data.len()
    );

    // 3. Mouse Click Latency (MouseDown -> Damage Frame)
    let t_click_start = std::time::Instant::now();
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::MouseDown {
                button: 0,
                x: 100,
                y: 100,
            },
        )
        .await
        .expect("send mousedown");
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::MouseUp {
                button: 0,
                x: 100,
                y: 100,
            },
        )
        .await
        .expect("send mouseup");

    let click_frame = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id && f.sequence > key_frame.sequence {
                    return f;
                }
            }
        }
    })
    .await;

    println!("3. Mouse Click:");
    match click_frame {
        Ok(f) => {
            let t_click_damage = t_click_start.elapsed();
            println!("   Input -> Damage Frame: {:?}", t_click_damage);
            println!(
                "   Dirty Rect: {}x{} at ({}, {})",
                f.width, f.height, f.x, f.y
            );
            println!("   Dirty Frame Payload Size: {} bytes", f.data.len());
        }
        Err(_) => {
            println!("   Click produced no damage (window content did not change visual state)");
        }
    }

    // 4. 10 Rapid Keypresses
    println!("4. 10 Rapid Keypresses:");
    let t_rapid_start = std::time::Instant::now();
    let mut last_seq = key_frame.sequence;
    for i in 0..10 {
        let ch = ((b'0' + i) as char).to_string();
        let _ = backend
            .send_input(
                &surface_id,
                GuiInputEvent::KeyDown {
                    key: ch.clone(),
                    code: "".to_string(),
                },
            )
            .await;
        let _ = backend
            .send_input(
                &surface_id,
                GuiInputEvent::KeyUp {
                    key: ch,
                    code: "".to_string(),
                },
            )
            .await;
    }

    let mut frames_received = 0;
    let timeout_rapid = Duration::from_millis(1500);
    let start_wait = std::time::Instant::now();
    while start_wait.elapsed() < timeout_rapid {
        if let Ok(Ok(f)) = tokio::time::timeout(Duration::from_millis(200), frame_rx.recv()).await {
            if f.surface_id == surface_id && f.sequence > last_seq {
                last_seq = f.sequence;
                frames_received += 1;
            }
        } else {
            break;
        }
    }
    let t_rapid_total = t_rapid_start.elapsed();
    println!(
        "   Total time for 10 rapid keypresses + coalesced frames: {:?}",
        t_rapid_total
    );
    println!("   Damage frames received: {}", frames_received);

    let _ = backend.close_surface(&surface_id).await;
}

#[tokio::test]
async fn test_x11_h264_streaming_unicode_touch_and_keyframe_recovery() {
    let _serial = x11_test_lock().lock().await;
    if !is_ffmpeg_x264_available() {
        eprintln!("Skipping X11 H.264 test: ffmpeg libx264 unavailable");
        return;
    }

    let backend = X11Backend::with_codec(None, StreamCodec::H264);
    if let Err(e) = backend.start().await {
        eprintln!("Skipping X11 H.264 test (Xvfb unavailable: {e:?})");
        return;
    }

    let mut frame_rx = backend.subscribe_frames();
    let mut lifecycle_rx = backend.subscribe_lifecycle();

    let pid = backend
        .spawn_app(
            "xterm",
            "xterm",
            &["-geometry".to_string(), "80x24".to_string()],
            "",
        )
        .await
        .expect("Failed to spawn xterm for H.264 test");
    assert!(pid > 0);

    let notif = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(n) = lifecycle_rx.recv().await {
                if n.state == SurfaceLifecycleState::Created {
                    return n;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for H.264 surface creation");
    let surface_id = notif.surface.surface_id.clone();

    let initial = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id && f.codec == "h264" {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for initial H.264 frame");

    assert_eq!(initial.codec, "h264");
    assert!(initial.is_keyframe, "initial H.264 frame must be IDR");
    assert!(
        contains_idr_keyframe(&initial.data),
        "NALs: {:?}",
        parse_annex_b_nal_types(&initial.data)
    );
    assert_eq!(initial.width % 2, 0);
    assert_eq!(initial.height % 2, 0);
    assert_eq!(initial.fps_hint, 30);

    // Send Unicode text + touch events
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::TextInput {
                text: "echo hi\n".to_string(),
            },
        )
        .await
        .expect("Failed to send TextInput");
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::Touch {
                pointer_id: 0,
                action: "touchstart".to_string(),
                x: 80,
                y: 80,
            },
        )
        .await
        .expect("Failed to send touchstart");
    backend
        .send_input(
            &surface_id,
            GuiInputEvent::Touch {
                pointer_id: 0,
                action: "touchend".to_string(),
                x: 80,
                y: 80,
            },
        )
        .await
        .expect("Failed to send touchend");

    // Request forced keyframe recovery
    backend
        .request_keyframe(Some(&surface_id))
        .await
        .expect("Failed to request keyframe");

    let recovered = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            if let Ok(f) = frame_rx.recv().await {
                if f.surface_id == surface_id
                    && f.codec == "h264"
                    && f.sequence > initial.sequence
                    && f.is_keyframe
                {
                    return f;
                }
            }
        }
    })
    .await
    .expect("Timed out waiting for forced IDR recovery frame");
    assert!(contains_idr_keyframe(&recovered.data));

    // Configure DPI + orientation + geometry
    backend
        .configure_surface_display(&surface_id, 0, 0, 720, 640, 192, "portrait")
        .await
        .expect("Failed to configure DPI and portrait display");

    let _ = backend.close_surface(&surface_id).await;
}

/// A switcher card for a window that is *not* streaming needs one still from the
/// host. This is the only path that can produce it, so it gets its own test:
/// a snapshot must be the right size, capped by the request, and contain actual
/// pixels from the window rather than an empty buffer.
#[tokio::test]
async fn test_x11_snapshot_surface_returns_downscaled_window() {
    let _serial = x11_test_lock().lock().await;
    let _ = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_test_writer()
        .try_init();
    let backend = X11Backend::new(None);
    if let Err(e) = backend.start().await {
        eprintln!("Skipping X11 snapshot test (Xvfb unavailable: {e:?})");
        return;
    }

    let pid = backend
        .spawn_app(
            "xterm",
            "xterm",
            &["-geometry".to_string(), "80x24".to_string()],
            "",
        )
        .await
        .expect("Failed to spawn xterm");
    assert!(pid > 0);

    // Wait until the window is registered with real geometry, not the default.
    let surface = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let surfaces = backend.list_surfaces().await;
            if let Some(s) = surfaces.into_iter().find(|s| s.width > 16 && s.height > 16) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|error| {
        panic!("Timed out waiting for a mapped window: {error:?}");
    });

    let still = backend
        .snapshot_surface(&surface.surface_id, 200)
        .await
        .expect("snapshot failed");

    assert!(still.width > 0 && still.height > 0);
    assert!(
        still.width.max(still.height) <= 200,
        "requested a 200px cap, got {}x{}",
        still.width,
        still.height
    );
    assert_eq!(
        still.rgba.len(),
        (still.width as usize) * (still.height as usize) * 4,
        "buffer is not width*height*4 RGBA"
    );
    // A blank capture would pass the size checks, so require non-zero pixels.
    assert!(
        still
            .rgba
            .chunks(4)
            .any(|px| px.len() == 4 && (px[0] > 0 || px[1] > 0 || px[2] > 0)),
        "snapshot is entirely black"
    );

    // Native size must be at least as large as the capped still.
    let native = backend
        .snapshot_surface(&surface.surface_id, 0)
        .await
        .expect("native snapshot failed");
    assert!(native.width >= still.width && native.height >= still.height);

    // An unknown surface is an error, never a blank image.
    let missing = backend.snapshot_surface("x11-win-0xdead", 200).await;
    assert!(missing.is_err(), "unknown surface produced a snapshot");

    let _ = backend.close_surface(&surface.surface_id).await;
}
