use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use kairo_core::os_image::{OsImageBundle, ResolvedApp, resolve_host_app};
use kairo_protocol::v1::{AppLaunchMode, AppOrigin, LaunchAppRequest, LinuxApp, MobileViewport};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::watch;

use crate::app_manager::{AppError, exec_words, executable_exists, primary_binary};
use crate::gui::{DisplaySize, toolkit_scale_env};

const MOBILE_USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

pub(crate) struct AppAdapterRegistry<'a> {
    image: &'a OsImageBundle,
}

impl<'a> AppAdapterRegistry<'a> {
    pub(crate) fn new(image: &'a OsImageBundle) -> Self {
        Self { image }
    }

    pub(crate) fn resolve(&self, app: &LinuxApp, package: Option<&str>) -> ResolvedApp {
        resolve_host_app(
            self.image,
            &app.app_id,
            package,
            &app.categories,
            app.is_terminal,
        )
    }
}

pub(crate) fn mobile_viewport(requested: Option<&MobileViewport>) -> MobileViewport {
    let requested = requested.cloned().unwrap_or_default();
    let scale = if requested.scale_milli == 0 {
        2
    } else {
        (requested.scale_milli.saturating_add(500) / 1000).clamp(1, 3)
    };
    let dimension = |value: u32, default: u32, maximum: u32| {
        (if value == 0 { default } else { value }).min(maximum / scale)
    };
    MobileViewport {
        width_dp: dimension(requested.width_dp, 400, 1440),
        height_dp: dimension(requested.height_dp, 800, 2560),
        scale_milli: scale * 1000,
    }
}

pub(crate) fn viewport_display(viewport: &MobileViewport) -> DisplaySize {
    let scale = viewport.scale_milli / 1000;
    DisplaySize {
        width: viewport.width_dp * scale,
        height: viewport.height_dp * scale,
        dpi: scale * 96,
    }
}

pub(crate) struct LaunchPlan {
    pub mode: AppLaunchMode,
    pub native_screen_id: String,
    pub adapter_profile: String,
    pub viewport: Option<MobileViewport>,
    pub display: DisplaySize,
    pub command: Option<AppCommand>,
}

pub(crate) struct AppCommand {
    pub program: String,
    pub arguments: Vec<String>,
    pub working_directory: String,
    broadway_daemon: Option<&'static str>,
}

impl LaunchPlan {
    pub(crate) fn resolve(
        request: &LaunchAppRequest,
        app: Option<&LinuxApp>,
    ) -> Result<Self, AppError> {
        let mode = app
            .map(LinuxApp::launch_mode)
            .unwrap_or(AppLaunchMode::MobileSurfaceStream);
        let viewport = (request.mobile_mode != Some(false))
            .then(|| mobile_viewport(request.viewport.as_ref()));
        let mut plan = Self {
            mode,
            native_screen_id: app.map_or_else(String::new, |app| app.native_screen_id.clone()),
            adapter_profile: app.map_or_else(String::new, |app| app.adapter_profile.clone()),
            display: viewport
                .as_ref()
                .map_or(DisplaySize::DESKTOP, viewport_display),
            viewport,
            command: None,
        };
        if mode != AppLaunchMode::MobileSurfaceStream {
            return Ok(plan);
        }
        let exec = app.map_or_else(
            || {
                if request.exec.is_empty() {
                    &request.app_id
                } else {
                    &request.exec
                }
            },
            |app| &app.exec,
        );
        let words = exec_words(exec)
            .filter(|words| !words.is_empty())
            .ok_or_else(|| {
                AppError::SpawnFailed("empty or malformed application command".into())
            })?;
        let binary = primary_binary(&words).unwrap_or(&words[0]);
        let binary_name = Path::new(binary)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let mut arguments = words[1..].to_vec();
        let mut program = words[0].clone();
        arguments.extend(request.args.iter().cloned());
        if let Some(viewport) = &plan.viewport
            && (chromium_app(&binary_name) || plan.adapter_profile == "vscode")
        {
            arguments = chromium_mobile_args(arguments, viewport);
        }
        let broadway_daemon = cfg!(target_os = "linux")
            .then(|| gtk_daemon(app, &binary_name))
            .flatten()
            .filter(|daemon| executable_exists(daemon));
        if cfg!(unix) && program.chars().any(char::is_whitespace) {
            arguments.insert(0, program);
            program = "/usr/bin/env".into();
        }
        plan.command = Some(AppCommand {
            program,
            arguments,
            working_directory: request.working_directory.clone(),
            broadway_daemon,
        });
        Ok(plan)
    }
}

fn chromium_app(binary: &str) -> bool {
    matches!(
        binary.trim_end_matches(".exe"),
        "chrome"
            | "chromium"
            | "chromium-browser"
            | "msedge"
            | "microsoft-edge"
            | "brave"
            | "brave-browser"
            | "vivaldi"
            | "vivaldi-stable"
            | "opera"
            | "code"
            | "code-oss"
            | "codium"
            | "cursor"
            | "discord"
            | "slack"
            | "obsidian"
            | "signal-desktop"
    ) || binary.starts_with("electron")
        || binary.starts_with("google-chrome")
}

fn chromium_mobile_args(mut args: Vec<String>, viewport: &MobileViewport) -> Vec<String> {
    let switches = [
        "--window-size",
        "--force-device-scale-factor",
        "--touch-events",
        "--user-agent",
    ];
    let mut skip_value = false;
    args.retain(|arg| {
        if std::mem::take(&mut skip_value) && !arg.starts_with('-') {
            return false;
        }
        let (name, value) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(name, value)| (name, Some(value)));
        if switches.contains(&name) {
            skip_value = value.is_none();
            return false;
        }
        true
    });
    let flags = [
        format!("--window-size={},{}", viewport.width_dp, viewport.height_dp),
        format!(
            "--force-device-scale-factor={}",
            viewport.scale_milli / 1000
        ),
        "--touch-events=enabled".into(),
        format!("--user-agent={MOBILE_USER_AGENT}"),
    ];
    // Everything after `--` is a positional argument.
    let end = args
        .iter()
        .position(|arg| arg == "--")
        .unwrap_or(args.len());
    args.splice(end..end, flags);
    args
}

fn gtk_daemon(app: Option<&LinuxApp>, binary: &str) -> Option<&'static str> {
    let profile = app.map_or("", |app| app.adapter_profile.as_str());
    if profile == "gtk4-broadway" || binary.starts_with("gtk4-") {
        return Some("gtk4-broadwayd");
    }
    if profile == "gtk-broadway"
        || matches!(
            binary,
            "inkscape" | "gimp-3.0" | "gtk3-demo" | "gtk3-widget-factory"
        )
        || app.is_some_and(|app| app.categories.iter().any(|item| item == "GTK"))
    {
        return Some("broadwayd");
    }
    None
}

impl AppCommand {
    pub(crate) async fn try_broadway(
        &self,
        display: DisplaySize,
        mut shutdown: watch::Receiver<()>,
    ) -> Option<(u32, String)> {
        let daemon = self.broadway_daemon?;
        let reservation = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .ok()?;
        let address = reservation.local_addr().ok()?;
        // Use a private application socket directory in addition to the local HTTP bind.
        let runtime = tempfile::tempdir().ok()?;
        let display_name = ":1";
        drop(reservation);
        let mut server = Command::new(daemon)
            .args([
                "--address=127.0.0.1",
                &format!("--port={}", address.port()),
                display_name,
            ])
            .env("XDG_RUNTIME_DIR", runtime.path())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if server.try_wait().ok()?.is_some() {
                    return None;
                }
                if TcpStream::connect(address).await.is_ok() {
                    return Some(());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .ok()??;
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_RUNTIME_DIR", runtime.path())
            .env("GDK_BACKEND", "broadway")
            .env("BROADWAY_DISPLAY", display_name)
            .envs(toolkit_scale_env(display.dpi))
            .kill_on_drop(true);
        if !self.working_directory.is_empty() {
            command.current_dir(PathBuf::from(&self.working_directory));
        }
        kairo_core::apply_unix_process_fallback(&mut command);
        let mut child = command.spawn().ok()?;
        let pid = child.id()?;
        // GTK binaries can exit immediately when their build lacks Broadway.
        tokio::select! {
            _ = child.wait() => return None,
            _ = server.wait() => return None,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {}
                _ = server.wait() => {}
                _ = shutdown.changed() => {}
            }
            kairo_core::signal_kill_scoped(Some(pid), None);
            let _ = child.kill().await;
            let _ = server.kill().await;
            drop(runtime);
        });
        Some((pid, format!("http://{address}/")))
    }
}

pub(crate) fn is_reviewed(profile: &str) -> bool {
    matches!(
        profile,
        "chrome"
            | "chromium"
            | "firefox"
            | "brave"
            | "edge"
            | "safari"
            | "opera"
            | "vivaldi"
            | "vscode"
            | "gimp"
            | "inkscape"
            | "vlc"
            | "libreoffice"
    )
}

pub(crate) fn is_package_eligible(app: &LinuxApp) -> bool {
    app.visibility() != kairo_protocol::v1::AppVisibility::Hidden && app.origin() != AppOrigin::Core
}
