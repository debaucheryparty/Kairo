//! Embedded iOS 18 Liquid shell configuration.

use super::schema::{
    OsAppAdapterRule, OsAppLaunchMode, OsAppVisibility, OsHomeLayout, OsImageBundle,
    OsNativeScreen, OsPageBlueprint, OsPageComponent, OsPageComponentKind, OsSystemAppSpec,
    OsThemeSpec, SCHEMA_VERSION,
};

pub const DEFAULT_IMAGE_ID: &str = "ios-18-liquid";
pub const DEFAULT_VERSION: &str = "18.4.0";
pub const DEFAULT_BUILD_NUMBER: u64 = 180400;

#[must_use]
pub fn default_bundle() -> OsImageBundle {
    use OsNativeScreen::{Files, Settings, Terminal};

    OsImageBundle {
        schema_version: SCHEMA_VERSION,
        image_id: DEFAULT_IMAGE_ID.into(),
        theme: OsThemeSpec {
            accent_color: "#007AFF".into(),
            background_color: "#10132D".into(),
            foreground_color: "#FFFFFF".into(),
            glass_color: "#66DDEBFF".into(),
            wallpaper_gradient: strings(&["#14162F", "#354576", "#8D71AB", "#EEA0AD"]),
            wallpaper_asset_digest_hex: None,
            icon_radius_dp: 14,
            panel_blur_dp: 24,
        },
        home_layout: OsHomeLayout {
            columns: 4,
            rows: 6,
            // Only apps that are real native screens over a host connection.
            // Anything else on Home is an app the host actually reported.
            app_ids: strings(&["settings"]),
            dock_app_ids: strings(&["files", "terminal"]),
        },
        system_apps: [
            (Terminal, "Terminal"),
            (Files, "Files"),
            (Settings, "Settings"),
        ]
        .into_iter()
        .map(|(screen, name)| OsSystemAppSpec {
            app_id: screen.as_str().into(),
            name: name.into(),
            native_screen_id: screen,
            launch_mode: screen.launch_mode(),
            visibility: OsAppVisibility::Home,
            icon_asset_digest_hex: None,
        })
        .collect(),
        app_adapter_rules: vec![
            browser_rule(
                "chrome",
                &["google-chrome", "google-chrome-stable", "com.google.Chrome"],
                &[
                    "google-chrome",
                    "google-chrome-stable",
                    "google-chrome-beta",
                    "google-chrome-unstable",
                ],
            ),
            browser_rule(
                "chromium",
                &["chromium", "chromium-browser", "org.chromium.Chromium"],
                &["chromium", "chromium-browser"],
            ),
            browser_rule(
                "firefox",
                &["firefox", "firefox-esr", "org.mozilla.firefox"],
                &["firefox", "firefox-esr"],
            ),
            browser_rule(
                "brave",
                &["brave-browser", "brave-browser-beta", "com.brave.Browser"],
                &["brave", "brave-browser", "brave-bin", "brave-browser-beta"],
            ),
            rule(
                "calculator",
                &[
                    "org.gnome.Calculator",
                    "gnome-calculator",
                    "org.kde.kcalc",
                    "galculator",
                    "xfce4-calculator",
                    "mate-calc",
                    "io.elementary.calculator",
                    "qalculate-gtk",
                ],
                &[
                    "gnome-calculator",
                    "kcalc",
                    "galculator",
                    "xfce4-calculator",
                    "mate-calc",
                    "elementary-calculator",
                    "qalculate-gtk",
                ],
                None,
            ),
            rule(
                "file-manager",
                &[
                    "org.gnome.Nautilus",
                    "nautilus",
                    "org.kde.dolphin",
                    "dolphin",
                    "thunar",
                    "org.xfce.Thunar",
                    "pcmanfm",
                    "nemo",
                    "caja",
                    "io.elementary.files",
                ],
                &[
                    "nautilus",
                    "dolphin",
                    "thunar",
                    "pcmanfm",
                    "pcmanfm-qt",
                    "nemo",
                    "caja",
                    "elementary-files",
                ],
                None,
            ),
            rule(
                "text-editor",
                &[
                    "org.gnome.TextEditor",
                    "org.gnome.gedit",
                    "gedit",
                    "mousepad",
                    "org.xfce.mousepad",
                    "org.kde.kate",
                    "org.kde.kwrite",
                    "xed",
                    "geany",
                    "org.geany.Geany",
                ],
                &[
                    "gnome-text-editor",
                    "gedit",
                    "mousepad",
                    "kate",
                    "kwrite",
                    "xed",
                    "geany",
                    "pluma",
                ],
                None,
            ),
            rule(
                "system-monitor",
                &[
                    "org.gnome.SystemMonitor",
                    "gnome-system-monitor",
                    "org.kde.plasma-systemmonitor",
                    "org.kde.ksysguard",
                    "xfce4-taskmanager",
                    "mate-system-monitor",
                ],
                &[
                    "gnome-system-monitor",
                    "plasma-systemmonitor",
                    "ksysguard",
                    "xfce4-taskmanager",
                    "mate-system-monitor",
                ],
                None,
            ),
            rule(
                "t3code",
                &["t3code", "t3-code", "com.t3tools.t3code"],
                &["t3code", "t3-code", "t3"],
                None,
            ),
            rule(
                "vscode",
                &[
                    "code",
                    "code-oss",
                    "codium",
                    "com.visualstudio.code",
                    "com.vscodium.codium",
                ],
                &[
                    "code",
                    "code-oss",
                    "visual-studio-code-bin",
                    "codium",
                    "vscodium",
                ],
                None,
            ),
            rule(
                "gimp",
                &["gimp", "gimp-2.10", "gimp-3.0", "org.gimp.GIMP"],
                &["gimp"],
                None,
            ),
            rule(
                "inkscape",
                &["inkscape", "org.inkscape.Inkscape"],
                &["inkscape"],
                None,
            ),
            rule("vlc", &["vlc", "org.videolan.VLC"], &["vlc"], None),
            rule(
                "libreoffice",
                &[
                    "libreoffice-startcenter",
                    "libreoffice-writer",
                    "libreoffice-calc",
                    "libreoffice-impress",
                    "libreoffice-draw",
                    "libreoffice-base",
                    "libreoffice-math",
                    "org.libreoffice.LibreOffice",
                ],
                &[
                    "libreoffice",
                    "libreoffice-fresh",
                    "libreoffice-still",
                    "libreoffice-writer",
                    "libreoffice-calc",
                    "libreoffice-impress",
                    "libreoffice-draw",
                    "libreoffice-base",
                    "libreoffice-math",
                ],
                None,
            ),
        ],
        // No host programs are installed behind the user's back: the catalog
        // only shows apps the host has, and the three native screens need none.
        app_requirements: Vec::new(),
        pages: vec![
            page("home", "Home", OsPageComponentKind::AppGrid),
            page("library", "App Library", OsPageComponentKind::AppLibrary),
            page("hosts", "Hosts", OsPageComponentKind::HostList),
            page("activity", "Activity", OsPageComponentKind::SystemStatus),
        ],
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// A browser still routes to the browser screen; the catalog keeps the host
/// browser itself as the Home entry, so no Safari tile is invented.
fn browser_rule(id: &str, desktop_ids: &[&str], package_names: &[&str]) -> OsAppAdapterRule {
    OsAppAdapterRule {
        id: id.into(),
        desktop_ids: strings(desktop_ids),
        package_names: strings(package_names),
        categories: Vec::new(),
        is_terminal: Some(false),
        launch_mode: OsAppLaunchMode::NativeBrowser,
        native_screen_id: Some(OsNativeScreen::Safari),
        adapter_profile: id.into(),
    }
}

fn rule(
    id: &str,
    desktop_ids: &[&str],
    package_names: &[&str],
    native_screen_id: Option<OsNativeScreen>,
) -> OsAppAdapterRule {
    OsAppAdapterRule {
        id: id.into(),
        desktop_ids: strings(desktop_ids),
        package_names: strings(package_names),
        categories: Vec::new(),
        is_terminal: Some(false),
        launch_mode: native_screen_id.map_or(
            OsAppLaunchMode::MobileSurfaceStream,
            OsNativeScreen::launch_mode,
        ),
        native_screen_id,
        adapter_profile: id.into(),
    }
}

fn page(id: &str, title: &str, kind: OsPageComponentKind) -> OsPageBlueprint {
    OsPageBlueprint {
        id: id.into(),
        title: title.into(),
        components: vec![OsPageComponent {
            kind,
            label: None,
            app_id: None,
        }],
    }
}
