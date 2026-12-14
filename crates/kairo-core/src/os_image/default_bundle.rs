//! Embedded iOS 18 Liquid shell configuration.

use super::schema::{
    OsAppAdapterRule, OsAppLaunchMode, OsAppRequirement, OsAppVisibility, OsHomeLayout,
    OsImageBundle, OsNativeScreen, OsPageBlueprint, OsPageComponent, OsPageComponentKind,
    OsSystemAppSpec, OsThemeSpec, SCHEMA_VERSION,
};

pub const DEFAULT_IMAGE_ID: &str = "ios-18-liquid";
pub const DEFAULT_VERSION: &str = "18.4.0";
pub const DEFAULT_BUILD_NUMBER: u64 = 180400;

#[must_use]
pub fn default_bundle() -> OsImageBundle {
    use OsNativeScreen::{
        Activity, Appstore, Calculator, Files, Hosts, Notes, Safari, Settings, Terminal,
    };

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
            app_ids: strings(&[
                "hosts",
                "notes",
                "calculator",
                "activity",
                "settings",
                "appstore",
            ]),
            dock_app_ids: strings(&["safari", "files", "terminal"]),
        },
        system_apps: [
            (Hosts, "Hosts"),
            (Safari, "Browser"),
            (Files, "Files"),
            (Terminal, "Terminal"),
            (Notes, "Notes"),
            (Calculator, "Calculator"),
            (Appstore, "Packages"),
            (Activity, "Activity"),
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
            rule(
                "chrome",
                &["google-chrome", "google-chrome-stable", "com.google.Chrome"],
                &[
                    "google-chrome",
                    "google-chrome-stable",
                    "google-chrome-beta",
                    "google-chrome-unstable",
                ],
                Some(Safari),
            ),
            rule(
                "chromium",
                &["chromium", "chromium-browser", "org.chromium.Chromium"],
                &["chromium", "chromium-browser"],
                Some(Safari),
            ),
            rule(
                "firefox",
                &["firefox", "firefox-esr", "org.mozilla.firefox"],
                &["firefox", "firefox-esr"],
                Some(Safari),
            ),
            rule(
                "brave",
                &["brave-browser", "brave-browser-beta", "com.brave.Browser"],
                &["brave", "brave-browser", "brave-bin", "brave-browser-beta"],
                Some(Safari),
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
                Some(Calculator),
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
                Some(Files),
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
                Some(Notes),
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
                Some(Activity),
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
        // The packages behind the iOS apps that are really host programs. A new
        // image declares its own set, and the agent installs what is missing.
        app_requirements: vec![
            requirement(
                "safari",
                Some(Safari),
                &["firefox-esr", "chromium", "firefox"],
            ),
            requirement(
                "notes",
                Some(Notes),
                &["gnome-text-editor", "gedit", "mousepad"],
            ),
            requirement(
                "calculator",
                Some(Calculator),
                &["gnome-calculator", "galculator", "mate-calc"],
            ),
            requirement("activity", Some(Activity), &["gnome-system-monitor"]),
        ],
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

fn requirement(
    app_id: &str,
    native_screen_id: Option<OsNativeScreen>,
    packages: &[&str],
) -> OsAppRequirement {
    OsAppRequirement {
        app_id: app_id.into(),
        native_screen_id,
        packages: strings(packages),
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
