#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use kairo_agent::app_manager::AppManager;
use kairo_agent::auth::ActorPrincipal;
use kairo_agent::config::GuiBackendPreference;
use kairo_agent::gui::encoder::{SurfaceFrameQueue, contains_idr_keyframe};
use kairo_agent::gui::wayland::build_wayland_app_env;
use kairo_agent::gui::{
    ApplicationProcess, GuiError, GuiInputEvent, RemoteGuiBackend, RemoteSurface, StreamCodec,
    SurfaceDamageFrame, SurfaceLifecycleNotification, SurfaceLifecycleState, select_gui_backend,
};
use tokio::sync::{Mutex, Notify, broadcast, mpsc};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FIXTURE_DIR: &str = "KAIRO_WAYLAND_E2E_FIXTURE";

fn install_tool(dir: &Path, name: &str, script: &str) -> std::io::Result<()> {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n"))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

fn run_fixture(dir: &Path, mode: &str) -> std::io::Result<Output> {
    Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "isolated_wayland_fixture",
            "--ignored",
            "--nocapture",
        ])
        .env("PATH", dir)
        .env("DISPLAY", ":host")
        .env(FIXTURE_DIR, dir)
        .env("KAIRO_WAYLAND_E2E_MODE", mode)
        .output()
}

fn assert_fixture_passed(result: Output) {
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn backend_preference_reports_missing_capture_and_input() -> TestResult {
    let dir = tempfile::tempdir()?;
    for binary in ["Xvfb", "sway", "swaymsg"] {
        install_tool(dir.path(), binary, "exit 1")?;
    }
    assert_fixture_passed(run_fixture(dir.path(), "grim")?);
    install_tool(dir.path(), "grim", "exit 1")?;
    assert_fixture_passed(run_fixture(dir.path(), "wtype")?);
    Ok(())
}

#[test]
fn app_environment_passes_private_wayland_and_xwayland_displays() {
    let runtime = Path::new("/tmp/kairo-test-wayland");
    let env: HashMap<_, _> = build_wayland_app_env(runtime, "wayland-1", Some(":17"))
        .into_iter()
        .collect();
    assert_eq!(env["XDG_RUNTIME_DIR"], runtime.as_os_str());
    assert_eq!(env["WAYLAND_DISPLAY"], "wayland-1");
    assert_eq!(env["DISPLAY"], ":17");
    assert_eq!(env["GDK_BACKEND"], "wayland,x11");
    assert_eq!(env["QT_QPA_PLATFORM"], "wayland;xcb");

    let native_only: HashMap<_, _> = build_wayland_app_env(runtime, "wayland-1", None)
        .into_iter()
        .collect();
    assert_eq!(native_only["WAYLAND_DISPLAY"], "wayland-1");
    assert!(!native_only.contains_key("DISPLAY"));
}

#[test]
fn wayland_focus_and_input_use_the_tracked_surface() -> TestResult {
    let dir = tempfile::tempdir()?;
    install_tool(
        dir.path(),
        "sway",
        r#"
        /usr/bin/touch "$XDG_RUNTIME_DIR/wayland-1" "$XDG_RUNTIME_DIR/sway-ipc.test.sock"
        printf ':17\n' > "$XDG_RUNTIME_DIR/kairo-xwayland-display"
        exec /bin/sleep 30
        "#,
    )?;
    install_tool(
        dir.path(),
        "swaymsg",
        r#"
        shift 2
        case "$*" in
            "-r -t get_tree")
                focus=$(/bin/cat "$KAIRO_WAYLAND_E2E_FIXTURE/focus" 2>/dev/null)
                one=$(/bin/cat "$KAIRO_WAYLAND_E2E_FIXTURE/one" 2>/dev/null)
                two=$(/bin/cat "$KAIRO_WAYLAND_E2E_FIXTURE/two" 2>/dev/null)
                a=false b=false
                if [ "$focus" = 1 ]; then a=true; fi
                if [ "$focus" = 2 ]; then b=true; fi
                printf '{"id":0,"focused":false,"rect":{"x":0,"y":0,"width":4,"height":4},"nodes":[
                {"id":1,"pid":%s,"focused":%s,"rect":{"x":0,"y":0,"width":2,"height":2}},
                {"id":2,"pid":%s,"focused":%s,"rect":{"x":2,"y":0,"width":2,"height":2}}]}\n' "${one:-null}" "$a" "${two:-null}" "$b"
                ;;
            "[con_id=1] focus") printf 1 > "$KAIRO_WAYLAND_E2E_FIXTURE/focus" ;;
            "[con_id=2] focus") printf 2 > "$KAIRO_WAYLAND_E2E_FIXTURE/focus" ;;
            "seat - cursor set 0 0") ;;
            *) printf '%s\n' "$*" >> "$KAIRO_WAYLAND_E2E_FIXTURE/pointer" ;;
        esac
        "#,
    )?;
    install_tool(dir.path(), "wtype", "exit 0")?;
    install_tool(dir.path(), "grim", r"printf 'P6\n2 2\n255\nabcdefghijkl'")?;
    install_tool(
        dir.path(),
        "sample-app",
        r#"
        printf '%s %s\n' "$WAYLAND_DISPLAY" "$DISPLAY" > "$KAIRO_WAYLAND_E2E_FIXTURE/app-env"
        exec /bin/sleep 30 >/dev/null 2>&1
        "#,
    )?;
    assert_fixture_passed(run_fixture(dir.path(), "focus")?);
    install_tool(dir.path(), "grim", "exit 1")?;
    assert_fixture_passed(run_fixture(dir.path(), "capture-probe")?);
    install_tool(dir.path(), "grim", r"printf 'P6\n2 2\n255\nabcdefghijkl'")?;
    install_tool(dir.path(), "wtype", "exit 1")?;
    assert_fixture_passed(run_fixture(dir.path(), "keyboard-probe")?);
    Ok(())
}

#[tokio::test]
#[ignore = "subprocess fixture helper invoked by run_fixture() with KAIRO_WAYLAND_E2E_MODE"]
async fn isolated_wayland_fixture() -> TestResult {
    let Some(dir) = std::env::var_os(FIXTURE_DIR).map(PathBuf::from) else {
        return Ok(());
    };
    let mode = std::env::var("KAIRO_WAYLAND_E2E_MODE")?;
    let backend = select_gui_backend(GuiBackendPreference::Wayland);
    assert_eq!(backend.backend_name(), "wayland-wlroots");

    let result = backend.start().await;
    match mode.as_str() {
        "grim" | "wtype" => {
            let auto = select_gui_backend(GuiBackendPreference::Auto);
            assert_eq!(auto.backend_name(), "x11-composite-damage");
            assert!(
                matches!(result, Err(GuiError::CapabilityUnavailable(_, reason)) if reason.contains(&mode))
            );
            return Ok(());
        }
        "capture-probe" | "keyboard-probe" => {
            let operation = if mode == "capture-probe" {
                "Wayland capture"
            } else {
                "Wayland keyboard input"
            };
            assert!(
                matches!(result, Err(GuiError::CapabilityUnavailable(capability, _)) if capability == operation)
            );
            return Ok(());
        }
        _ => result?,
    }

    assert_eq!(
        select_gui_backend(GuiBackendPreference::Auto).backend_name(),
        "wayland-wlroots"
    );

    let mut lifecycle = backend.subscribe_lifecycle();
    let mut frames = backend.subscribe_frames();
    for app in ["one", "two"] {
        let pid = backend.spawn_app(app, "sample-app", &[], "").await?;
        std::fs::write(dir.join(app), pid.to_string())?;
    }
    let mut surfaces = HashMap::new();
    while surfaces.len() < 2 {
        let notice = tokio::time::timeout(Duration::from_secs(3), lifecycle.recv()).await??;
        if notice.state == SurfaceLifecycleState::Created {
            surfaces.insert(notice.surface.app_id, notice.surface.surface_id);
        }
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("app-env"))?.trim(),
        "wayland-1 :17"
    );

    let one = &surfaces["one"];
    let two = &surfaces["two"];
    let pointer = GuiInputEvent::MouseMove { x: 1, y: 1 };
    assert!(matches!(
        backend.focus_surface("unknown").await,
        Err(GuiError::SurfaceNotFound(id)) if id == "unknown"
    ));
    assert!(matches!(
        backend.send_input("unknown", pointer.clone()).await,
        Err(GuiError::SurfaceNotFound(id)) if id == "unknown"
    ));

    backend.focus_surface(one).await?;
    let frame = tokio::time::timeout(Duration::from_secs(3), frames.recv()).await??;
    assert_eq!(&frame.surface_id, one);
    assert!(frame.is_keyframe);
    assert!(backend.send_input(two, pointer.clone()).await.is_err());
    backend.send_input(one, pointer.clone()).await?;
    backend.focus_surface(two).await?;
    let resumed = tokio::time::timeout(Duration::from_secs(3), frames.recv()).await??;
    assert_eq!(&resumed.surface_id, two);
    assert!(resumed.is_keyframe);
    backend.send_input(two, pointer).await?;

    let state: HashMap<_, _> = backend
        .list_surfaces()
        .await
        .into_iter()
        .map(|s| (s.surface_id, s.state))
        .collect();
    assert_eq!(state[one], SurfaceLifecycleState::Unfocused);
    assert_eq!(state[two], SurfaceLifecycleState::Focused);
    assert_eq!(
        std::fs::read_to_string(dir.join("pointer"))?,
        "seat - cursor set 1 1\nseat - cursor set 3 1\n"
    );
    for surface_id in [one, two] {
        assert!(backend.close_surface(surface_id).await?);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires headless Sway, grim, wtype, XWayland, xmessage and FFmpeg with libx264"]
async fn real_xwayland_windows_capture_and_focus() -> TestResult {
    let backend = select_gui_backend(GuiBackendPreference::Wayland);
    backend.start().await?;
    backend.set_stream_codec(StreamCodec::H264).await?;
    let mut frames = backend.subscribe_frames();
    let mut lifecycle = backend.subscribe_lifecycle();
    let mut surface_ids = Vec::new();
    for title in ["first", "second"] {
        let pid = backend
            .spawn_app(title, "xmessage", &[title.to_owned()], "")
            .await?;
        let focused = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let notice = lifecycle.recv().await?;
                if notice.state == SurfaceLifecycleState::Focused && notice.surface.pid == Some(pid)
                {
                    break Ok::<_, broadcast::error::RecvError>(notice.surface.surface_id);
                }
            }
        })
        .await??;
        let frame = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await??;
        assert_eq!(frame.surface_id, focused);
        assert_eq!(frame.codec, "h264");
        assert!(frame.is_keyframe && contains_idr_keyframe(&frame.data));
        surface_ids.push(focused);
    }
    let first = &surface_ids[0];
    backend.focus_surface(first).await?;
    let resumed = tokio::time::timeout(Duration::from_secs(5), frames.recv()).await??;
    assert_eq!(&resumed.surface_id, first);
    assert_eq!(resumed.codec, "h264");
    assert!(resumed.is_keyframe && contains_idr_keyframe(&resumed.data));
    backend
        .send_input(first, GuiInputEvent::MouseMove { x: 20, y: 20 })
        .await?;
    backend
        .send_input(
            first,
            GuiInputEvent::TextInput {
                text: "sample".into(),
            },
        )
        .await?;
    for surface_id in surface_ids {
        assert!(backend.close_surface(&surface_id).await?);
    }
    Ok(())
}

struct FrameBackend {
    surfaces: Vec<RemoteSurface>,
    processes: Vec<ApplicationProcess>,
    frames: broadcast::Sender<SurfaceDamageFrame>,
    lifecycle: broadcast::Sender<SurfaceLifecycleNotification>,
    keyframes: StdMutex<Vec<String>>,
}

impl FrameBackend {
    fn frame(&self, surface_id: &str, sequence: u64, keyframe: bool) {
        let _ = self.frames.send(SurfaceDamageFrame {
            surface_id: surface_id.into(),
            sequence,
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            codec: "h264".into(),
            data: vec![0],
            timestamp_us: sequence,
            is_full_frame: keyframe,
            is_keyframe: keyframe,
            fps_hint: 30,
        });
    }

    fn lifecycle(&self, surface_id: &str, state: SurfaceLifecycleState) {
        if let Some(surface) = self.surfaces.iter().find(|s| s.surface_id == surface_id) {
            let _ = self.lifecycle.send(SurfaceLifecycleNotification {
                surface: surface.clone(),
                state,
            });
        }
    }
}

#[async_trait]
impl RemoteGuiBackend for FrameBackend {
    async fn start(&self) -> Result<(), GuiError> {
        Ok(())
    }
    async fn spawn_app(&self, _: &str, _: &str, _: &[String], _: &str) -> Result<u32, GuiError> {
        Ok(1)
    }
    async fn configure_surface(
        &self,
        _: &str,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) -> Result<(), GuiError> {
        Ok(())
    }
    async fn focus_surface(&self, _: &str) -> Result<(), GuiError> {
        Ok(())
    }
    async fn send_input(&self, _: &str, _: GuiInputEvent) -> Result<(), GuiError> {
        Ok(())
    }
    async fn close_surface(&self, _: &str) -> Result<bool, GuiError> {
        Ok(true)
    }
    async fn list_surfaces(&self) -> Vec<RemoteSurface> {
        self.surfaces.clone()
    }
    async fn list_processes(&self) -> Vec<ApplicationProcess> {
        self.processes.clone()
    }
    async fn refresh_surface(&self, surface_id: Option<&str>) -> Result<(), GuiError> {
        if let Some(id) = surface_id {
            self.keyframes
                .lock()
                .map_err(|e| GuiError::BackendError(e.to_string()))?
                .push(id.into());
        }
        Ok(())
    }
    fn subscribe_frames(&self) -> broadcast::Receiver<SurfaceDamageFrame> {
        self.frames.subscribe()
    }
    fn subscribe_lifecycle(&self) -> broadcast::Receiver<SurfaceLifecycleNotification> {
        self.lifecycle.subscribe()
    }
}

type FrameQueue = Arc<Mutex<SurfaceFrameQueue>>;

async fn wait_for_frames(
    queue: &FrameQueue,
    notify: &Notify,
    id: &str,
    count: usize,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let updated = notify.notified();
            if queue.lock().await.len_for_surface(id) >= count {
                break;
            }
            updated.await;
        }
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn app_manager_sends_one_background_snapshot_and_resumes_at_keyframe() -> TestResult {
    let principal = ActorPrincipal::for_session("token", false, "session");
    let mut surfaces = Vec::new();
    let mut processes = Vec::new();
    for (id, pid) in [("first", 1), ("second", 2), ("marker", 3)] {
        surfaces.push(RemoteSurface {
            surface_id: id.into(),
            app_id: id.into(),
            title: id.into(),
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            state: SurfaceLifecycleState::Created,
            is_transient: false,
            parent_surface_id: None,
            pid: Some(pid),
        });
        processes.push(ApplicationProcess {
            pid,
            app_id: id.into(),
            state: "running".into(),
            start_time: 0,
            exit_code: None,
            surface_ids: vec![id.into()],
            owner_id: Some(principal.resource_owner().into()),
        });
    }
    let backend = Arc::new(FrameBackend {
        surfaces,
        processes,
        frames: broadcast::channel(32).0,
        lifecycle: broadcast::channel(16).0,
        keyframes: StdMutex::new(Vec::new()),
    });
    let manager = AppManager::with_backend(backend.clone());
    let (lifecycle, mut lifecycle_rx) = mpsc::channel(16);
    let queue = Arc::new(Mutex::new(SurfaceFrameQueue::new(8)));
    let notify = Arc::new(Notify::new());
    let handles =
        manager.attach_session(principal.clone(), lifecycle, queue.clone(), notify.clone());
    if let Some(init) = handles.last() {
        init.abort();
    }

    manager.focus_surface(&principal, "first").await?;
    backend.frame("second", 1, false);
    backend.frame("second", 2, true);
    backend.frame("second", 3, true);
    backend.frame("first", 1, true);
    backend.frame("first", 2, false);
    wait_for_frames(&queue, &notify, "first", 2).await?;
    let mut drawn = HashMap::new();
    while let Some((id, frame)) = queue.lock().await.pop_next() {
        drawn
            .entry(id)
            .or_insert_with(Vec::new)
            .push(frame.sequence);
    }
    assert_eq!(drawn["first"], [1, 2]);
    assert_eq!(drawn["second"], [2]);

    backend.lifecycle("first", SurfaceLifecycleState::Unfocused);
    tokio::time::timeout(Duration::from_secs(3), lifecycle_rx.recv()).await?;
    manager.focus_surface(&principal, "second").await?;
    backend.frame("first", 3, true);
    backend.frame("second", 4, false);
    backend.frame("marker", 1, true);
    wait_for_frames(&queue, &notify, "marker", 1).await?;
    {
        let mut queue = queue.lock().await;
        assert_eq!(queue.len_for_surface("first"), 0);
        assert_eq!(queue.len_for_surface("second"), 0);
        assert_eq!(
            queue.pop_next().map(|(id, _)| id).as_deref(),
            Some("marker")
        );
    }
    backend.frame("second", 5, true);
    backend.frame("second", 6, false);
    wait_for_frames(&queue, &notify, "second", 2).await?;
    let mut queue = queue.lock().await;
    assert_eq!(queue.len_for_surface("first"), 0);
    let Some((_, resumed)) = queue.pop_next() else {
        panic!("missing resumed keyframe")
    };
    assert_eq!(resumed.sequence, 5);
    assert!(resumed.is_keyframe);
    let Some((_, delta)) = queue.pop_next() else {
        panic!("missing resumed delta")
    };
    assert_eq!(delta.sequence, 6);
    let calls = backend
        .keyframes
        .lock()
        .map_err(|e| GuiError::BackendError(e.to_string()))?;
    assert_eq!(calls.as_slice(), ["first", "second"]);
    for handle in handles {
        handle.abort();
    }
    Ok(())
}
