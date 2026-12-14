use std::path::Path;

use kairo_core::os_image::{OsImageBundle, ResolvedApp, resolve_host_app};
use kairo_protocol::v1::{AppLaunchMode, LaunchAppRequest, LinuxApp, MobileViewport};

use crate::app_manager::{AppError, exec_words, primary_binary};
use crate::gui::DisplaySize;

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
        let explicit_exec = if !request.exec.is_empty() {
            request.exec.as_str()
        } else {
            app.map_or("", |entry| entry.exec.as_str())
        };
        if mode != AppLaunchMode::MobileSurfaceStream
            && !(mode == AppLaunchMode::NativeBrowser && !explicit_exec.is_empty())
        {
            return Ok(plan);
        }
        let exec = if explicit_exec.is_empty() {
            request.app_id.as_str()
        } else {
            explicit_exec
        };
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
        if cfg!(unix) && program.chars().any(char::is_whitespace) {
            arguments.insert(0, program);
            program = "/usr/bin/env".into();
        }
        plan.command = Some(AppCommand {
            program,
            arguments,
            working_directory: request.working_directory.clone(),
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
