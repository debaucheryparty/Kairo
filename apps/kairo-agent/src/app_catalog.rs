use std::path::Path;

use kairo_core::os_image::{HostAppBindingOverlay, OsImageBundle, OsNativeScreen, default_bundle};
use kairo_protocol::v1::{AppLaunchMode, AppListScope, AppOrigin, AppVisibility, LinuxApp};

use crate::app_adapter::{AppAdapterRegistry, is_reviewed};
use crate::app_manager::{exec_words, primary_binary};

// IDs must match the image bundle's `system_apps` ids (which are
// `OsNativeScreen::as_str()`), otherwise the fallback duplicates the real entry.
const CORE_APPS: [(&str, &str, OsNativeScreen); 4] = [
    ("terminal", "Terminal", OsNativeScreen::Terminal),
    ("files", "Files", OsNativeScreen::Files),
    ("safari", "Browser", OsNativeScreen::Safari),
    ("activity", "Activity", OsNativeScreen::Activity),
];

pub(crate) struct AppCatalog {
    apps: Vec<LinuxApp>,
}

impl AppCatalog {
    pub(crate) fn new(
        image: &OsImageBundle,
        bindings: HostAppBindingOverlay,
        discovered: Vec<LinuxApp>,
    ) -> Self {
        let registry = AppAdapterRegistry::new(image);
        let reviewed_image = default_bundle();
        let reviewed = AppAdapterRegistry::new(&reviewed_image);
        let mut apps = core_apps(image);
        let mut adopted_screens: Vec<String> = Vec::new();
        for mut app in discovered {
            if apps.iter().any(|existing| existing.app_id == app.app_id) {
                continue;
            }
            let package = bindings
                .bindings
                .iter()
                .find(|binding| desktop_ids_match(&binding.desktop_id, &app.app_id))
                .map(|binding| binding.package_name.as_str());
            classify(&registry, &reviewed, &mut app, package);

            if !app.native_screen_id.is_empty() && !app.exec.is_empty() {
                if let Some(core) = apps.iter_mut().find(|existing| {
                    existing.origin() == AppOrigin::Core
                        && existing.app_id == app.native_screen_id
                        && existing.exec.is_empty()
                }) {
                    if core.app_id == "safari" && !app.name.trim().is_empty() {
                        core.name.clone_from(&app.name);
                    }
                    core.exec.clone_from(&app.exec);
                    core.platform.clone_from(&app.platform);
                    if core.icon_png.is_empty() && !app.icon_png.is_empty() {
                        core.icon_png.clone_from(&app.icon_png);
                    }
                    if core.adapter_profile.is_empty() && !app.adapter_profile.is_empty() {
                        core.adapter_profile.clone_from(&app.adapter_profile);
                    }
                }
                if !adopted_screens.contains(&app.native_screen_id) {
                    adopted_screens.push(app.native_screen_id.clone());
                    if app.visibility() == AppVisibility::Home {
                        // Keep the primary core tile on Home instead of showing both "Safari" and "Firefox".
                        app.visibility = AppVisibility::Library.into();
                    }
                }
            }

            apps.push(app);
        }
        apps.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then_with(|| left.app_id.cmp(&right.app_id))
        });
        Self { apps }
    }

    pub(crate) fn list(self, scope: AppListScope) -> Vec<LinuxApp> {
        self.apps
            .into_iter()
            .filter(|app| match scope {
                AppListScope::Unspecified | AppListScope::Home => {
                    app.visibility() == AppVisibility::Home
                }
                AppListScope::Library => app.visibility() == AppVisibility::Library,
                AppListScope::Catalog => app.visibility() != AppVisibility::Hidden,
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, app_id: &str) -> Option<&LinuxApp> {
        self.apps
            .iter()
            .find(|app| desktop_ids_match(&app.app_id, app_id))
    }
}

pub(crate) fn desktop_ids_match(left: &str, right: &str) -> bool {
    left.strip_suffix(".desktop")
        .unwrap_or(left)
        .eq_ignore_ascii_case(right.strip_suffix(".desktop").unwrap_or(right))
}

fn core_apps(image: &OsImageBundle) -> Vec<LinuxApp> {
    let mut apps: Vec<_> = CORE_APPS
        .iter()
        .map(|&(id, name, screen)| {
            let spec = image.system_apps.iter().find(|spec| spec.app_id == id);
            let screen = spec.map_or(screen, |spec| spec.native_screen_id);
            let mode: AppLaunchMode = screen.launch_mode().into();
            let name = spec.map_or(name, |spec| spec.name.as_str());
            core_app(id, name, screen, mode, AppVisibility::Home)
        })
        .collect();
    for spec in &image.system_apps {
        if apps.iter().any(|app| app.app_id == spec.app_id) {
            continue;
        }
        let visibility = match spec.visibility.into() {
            AppVisibility::Hidden => AppVisibility::Hidden,
            AppVisibility::Home => AppVisibility::Home,
            _ => AppVisibility::Library,
        };
        apps.push(core_app(
            &spec.app_id,
            &spec.name,
            spec.native_screen_id,
            spec.launch_mode.into(),
            visibility,
        ));
    }
    apps
}

fn core_app(
    id: &str,
    name: &str,
    screen: OsNativeScreen,
    mode: AppLaunchMode,
    visibility: AppVisibility,
) -> LinuxApp {
    LinuxApp {
        app_id: id.into(),
        name: name.into(),
        is_terminal: mode == AppLaunchMode::NativeTerminal,
        app_kind: if mode == AppLaunchMode::NativeTerminal {
            "terminal"
        } else {
            "gui"
        }
        .into(),
        platform: "kairo".into(),
        origin: AppOrigin::Core.into(),
        visibility: visibility.into(),
        launch_mode: mode.into(),
        native_screen_id: screen.as_str().into(),
        ..Default::default()
    }
}

fn classify(
    registry: &AppAdapterRegistry<'_>,
    reviewed: &AppAdapterRegistry<'_>,
    app: &mut LinuxApp,
    package: Option<&str>,
) {
    let words = exec_words(&app.exec).unwrap_or_default();
    let binary = primary_binary(&words).unwrap_or_default();
    let binary = binary
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let binary = binary.strip_suffix(".exe").unwrap_or(&binary);
    let platform_app = if app.platform == "macos" {
        Path::new(&app.app_id)
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    } else if app.platform == "windows" {
        binary
    } else {
        &app.app_id
    };
    let lookup = LinuxApp {
        app_id: platform_app.into(),
        categories: app.categories.clone(),
        is_terminal: app.is_terminal,
        ..Default::default()
    };
    let (_, _, mut mode, mut screen, mut profile) = registry.resolve(&lookup, package);
    // Review comes from the built-in exact launchers, independently of OTA rules.
    let (_, _, _, _, reviewed_profile) = reviewed.resolve(&lookup, None);
    let alias = reviewed_alias(platform_app);
    let approved = is_reviewed(&reviewed_profile) || alias.is_some();
    if let Some((alias_id, browser)) = alias {
        if profile.is_empty() {
            profile = alias_id.into();
            if browser {
                mode = AppLaunchMode::NativeBrowser;
                screen = OsNativeScreen::Safari.as_str().into();
            }
        }
    }
    if profile.is_empty() && is_reviewed(&reviewed_profile) {
        // Use the default mapping for reviewed launchers omitted by the active image.
        let (_, _, default_mode, default_screen, _) = reviewed.resolve(&lookup, None);
        mode = default_mode;
        screen = default_screen;
        profile = reviewed_profile;
    }
    // A terminal entry always runs in the native terminal surface. Falling back
    // to a streamed surface would force a video pipeline for a text program.
    let terminal_entry = app.is_terminal
        || app.app_kind == "terminal"
        || app
            .categories
            .iter()
            .any(|category| category.eq_ignore_ascii_case("terminalemulator"));
    if terminal_entry {
        mode = AppLaunchMode::NativeTerminal;
        screen = OsNativeScreen::Terminal.as_str().into();
        app.app_kind = "terminal".into();
        app.is_terminal = true;
    }
    let utility = app.is_terminal
        || utility_category(&app.categories)
        || matches!(
            profile.as_str(),
            "calculator" | "file-manager" | "text-editor" | "system-monitor"
        )
        || system_path(&app.app_id, &app.platform)
        || matches!(
            binary,
            "control"
                | "taskmgr"
                | "regedit"
                | "mmc"
                | "msconfig"
                | "explorer"
                | "settings"
                | "synaptic"
        );
    let suppressed = helper_binary(binary) || {
        let raw_cli = raw_cli_binary(binary) || app.app_kind == "cli";
        raw_cli && (profile.is_empty() || mode == AppLaunchMode::MobileSurfaceStream)
    };
    let (origin, visibility) = if suppressed {
        (AppOrigin::SystemUtility, AppVisibility::Hidden)
    } else if approved {
        (
            if package.is_some() {
                AppOrigin::UserInstalled
            } else {
                AppOrigin::Curated
            },
            AppVisibility::Home,
        )
    } else if utility {
        (AppOrigin::SystemUtility, AppVisibility::Library)
    } else if package.is_some() {
        (AppOrigin::UserInstalled, AppVisibility::Home)
    } else if !profile.is_empty() {
        (AppOrigin::Curated, AppVisibility::Library)
    } else {
        (AppOrigin::SystemUtility, AppVisibility::Hidden)
    };
    // A parsed CLI entry can be routed only if a native adapter accepts it.
    if app.app_kind == "cli" && visibility != AppVisibility::Hidden {
        app.app_kind = "terminal".into();
    }
    app.origin = origin.into();
    app.visibility = visibility.into();
    app.launch_mode = mode.into();
    app.native_screen_id = screen;
    app.adapter_profile = profile;
}

fn reviewed_alias(id: &str) -> Option<(&'static str, bool)> {
    let id = id
        .strip_suffix(".desktop")
        .unwrap_or(id)
        .to_ascii_lowercase();
    Some(match id.as_str() {
        "google chrome" | "chrome" | "google-chrome-beta" | "google-chrome-unstable" => {
            ("chrome", true)
        }
        "safari" => ("safari", true),
        "microsoft edge"
        | "msedge"
        | "microsoft-edge"
        | "microsoft-edge-stable"
        | "com.microsoft.edge" => ("edge", true),
        "brave browser" | "brave" => ("brave", true),
        "opera" | "com.opera.opera" => ("opera", true),
        "vivaldi" | "vivaldi-stable" | "com.vivaldi.vivaldi" => ("vivaldi", true),
        "visual studio code" | "vscodium" | "vscode" => ("vscode", false),
        "libreoffice" | "soffice" => ("libreoffice", false),
        _ => return None,
    })
}

fn utility_category(categories: &[String]) -> bool {
    categories.iter().any(|category| {
        matches!(
            category.to_ascii_lowercase().as_str(),
            "settings"
                | "hardwaresettings"
                | "system"
                | "packagemanager"
                | "monitor"
                | "utility"
                | "accessories"
                | "desktopsettings"
                | "security"
                | "filesystem"
                | "filemanager"
                | "terminalemulator"
        )
    })
}

fn system_path(id: &str, platform: &str) -> bool {
    (platform == "macos" && id.starts_with("/System/Applications/"))
        || (platform == "windows" && {
            let id = id.to_ascii_lowercase();
            [
                "\\accessories\\",
                "\\windows tools\\",
                "\\administrative tools\\",
                "\\system tools\\",
            ]
            .iter()
            .any(|part| id.contains(part))
        })
}

pub(crate) fn helper_binary(binary: &str) -> bool {
    let binary = binary.to_ascii_lowercase();
    ["fcitx", "ibus", "avahi-", "xdg-"]
        .iter()
        .any(|prefix| binary.starts_with(prefix))
        || matches!(binary.as_str(), "im-config" | "yelp" | "policytool")
        || (binary.contains("openjdk") && binary.contains("policytool"))
}

pub(crate) fn raw_cli_binary(binary: &str) -> bool {
    matches!(
        binary,
        "vi" | "vim"
            | "nvim"
            | "nano"
            | "emacs-nox"
            | "ed"
            | "joe"
            | "micro"
            | "helix"
            | "hx"
            | "top"
            | "htop"
            | "btop"
            | "atop"
            | "iotop"
            | "nmon"
            | "glances"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kairo_core::os_image::{HostAppBindingOverlay, OsNativeScreen};

    fn discovered(app_id: &str, exec: &str, kind: &str) -> LinuxApp {
        LinuxApp {
            app_id: app_id.into(),
            name: app_id.into(),
            exec: exec.into(),
            app_kind: kind.into(),
            platform: "linux".into(),
            ..Default::default()
        }
    }

    fn catalog(discovered_apps: Vec<LinuxApp>) -> AppCatalog {
        AppCatalog::new(
            &default_bundle(),
            HostAppBindingOverlay::default(),
            discovered_apps,
        )
    }

    #[test]
    fn core_apps_always_appear_on_home() {
        let apps = catalog(Vec::new()).list(AppListScope::Home);
        let ids: Vec<&str> = apps.iter().map(|app| app.app_id.as_str()).collect();
        for expected in ["terminal", "files", "safari", "activity"] {
            assert!(ids.contains(&expected), "missing core app {expected}");
        }
        assert!(
            apps.iter()
                .all(|app| app.visibility() == AppVisibility::Home)
        );
        assert!(apps.iter().all(|app| app.origin() == AppOrigin::Core));
    }

    #[test]
    fn home_scope_excludes_library_and_hidden() {
        let apps = catalog(Vec::new()).list(AppListScope::Home);
        assert!(
            apps.iter()
                .all(|app| app.visibility() == AppVisibility::Home),
            "home scope leaked a non-home app"
        );
    }

    #[test]
    fn catalog_scope_never_leaks_hidden_apps() {
        let apps = catalog(vec![
            discovered("yad", "/usr/bin/yad", "gui"),
            discovered("htop", "/usr/bin/htop", "cli"),
        ])
        .list(AppListScope::Catalog);
        assert!(
            apps.iter()
                .all(|app| app.visibility() != AppVisibility::Hidden),
            "catalog exposed a suppressed helper"
        );
    }

    #[test]
    fn reviewed_browser_launches_native_browser_not_video() {
        let apps = catalog(vec![discovered(
            "google-chrome",
            "/usr/bin/google-chrome %U",
            "gui",
        )])
        .list(AppListScope::Catalog);
        let Some(chrome) = apps.iter().find(|app| app.app_id == "google-chrome") else {
            panic!("chrome should be visible");
        };
        assert_eq!(chrome.launch_mode(), AppLaunchMode::NativeBrowser);
        assert_ne!(chrome.launch_mode(), AppLaunchMode::MobileSurfaceStream);
        assert_eq!(chrome.native_screen_id, OsNativeScreen::Safari.as_str());
    }

    #[test]
    fn safari_adopts_installed_browser_exec_and_avoids_home_duplicate() {
        for (browser_id, exec) in [
            ("firefox", "/usr/bin/firefox %u"),
            ("google-chrome", "/usr/bin/google-chrome %U"),
        ] {
            let home = catalog(vec![discovered(browser_id, exec, "gui")]).list(AppListScope::Home);
            let Some(safari) = home.iter().find(|app| app.app_id == "safari") else {
                panic!("{browser_id}: Home must keep the safari core tile");
            };
            assert_eq!(safari.name, browser_id);
            assert_eq!(
                safari.exec, exec,
                "{browser_id}: safari must adopt the installed browser's exec"
            );
            assert_eq!(
                home.iter().filter(|app| app.app_id == "safari").count(),
                1,
                "{browser_id}: Home must keep exactly one safari tile"
            );
            assert!(
                !home.iter().any(|app| app.app_id == browser_id),
                "{browser_id}: Home must not duplicate the adopted browser"
            );
            let library =
                catalog(vec![discovered(browser_id, exec, "gui")]).list(AppListScope::Library);
            assert!(
                library.iter().any(|app| app.app_id == browser_id),
                "{browser_id}: the discovered browser must remain in the library"
            );
        }
    }

    #[test]
    fn terminal_app_routes_to_native_terminal() {
        let apps = catalog(vec![discovered(
            "org.gnome.Terminal",
            "gnome-terminal",
            "terminal",
        )])
        .list(AppListScope::Catalog);
        let Some(terminal) = apps.iter().find(|app| app.app_id == "org.gnome.Terminal") else {
            panic!("terminal should be visible");
        };
        assert_eq!(terminal.launch_mode(), AppLaunchMode::NativeTerminal);
    }

    #[test]
    fn raw_cli_is_suppressed_from_home() {
        let apps =
            catalog(vec![discovered("htop", "/usr/bin/htop", "gui")]).list(AppListScope::Catalog);
        assert!(
            !apps.iter().any(|app| app.app_id == "htop"),
            "raw CLI binary must not be offered as an app"
        );
    }

    #[test]
    fn duplicate_ids_are_listed_once() {
        let apps = catalog(vec![
            discovered("terminal", "xterm", "terminal"),
            discovered("terminal", "xterm", "terminal"),
        ])
        .list(AppListScope::Catalog);
        let count = apps.iter().filter(|app| app.app_id == "terminal").count();
        assert_eq!(count, 1, "duplicate app ids must collapse");
    }

    #[test]
    fn desktop_suffix_matches_id() {
        assert!(desktop_ids_match("foo.desktop", "foo"));
        assert!(desktop_ids_match("Foo", "foo.desktop"));
        assert!(!desktop_ids_match("foo", "bar"));
    }

    #[test]
    fn library_app_hidden_from_home_but_listed_in_library() {
        // An unreviewed utility-category GUI app (not a raw CLI, not reviewed)
        // classifies as Library, which is the exact shape the live path uses.
        let mut app = discovered("gnome-disk-utility", "/usr/bin/gnome-disks", "gui");
        app.categories = vec!["Utility".into()];
        let home = catalog(vec![app.clone()]).list(AppListScope::Home);
        assert!(
            !home
                .iter()
                .any(|listed| listed.app_id == "gnome-disk-utility"),
            "library app leaked into home scope"
        );
        let library = catalog(vec![app]).list(AppListScope::Library);
        let Some(entry) = library
            .iter()
            .find(|listed| listed.app_id == "gnome-disk-utility")
        else {
            panic!("library app should appear in library scope");
        };
        assert_eq!(entry.visibility(), AppVisibility::Library);
    }

    #[test]
    fn hidden_app_never_appears_in_catalog() {
        let app = discovered("fcitx", "/usr/bin/fcitx", "gui");
        let apps = catalog(vec![app]).list(AppListScope::Catalog);
        assert!(
            !apps.iter().any(|listed| listed.app_id == "fcitx"),
            "hidden helper leaked into catalog scope"
        );
        assert!(
            apps.iter()
                .all(|listed| listed.visibility() != AppVisibility::Hidden),
            "catalog scope must never expose hidden apps"
        );
    }

    #[test]
    fn get_finds_app_despite_desktop_suffix_mismatch() {
        let catalog = catalog(vec![discovered("foo.desktop", "/usr/bin/foo", "gui")]);
        let by_full = catalog.get("foo.desktop");
        let by_stem = catalog.get("foo");
        assert!(by_full.is_some(), "lookup by full desktop id failed");
        assert!(by_stem.is_some(), "lookup by bare stem failed");
        assert_eq!(
            by_full.map(|app| &app.app_id),
            by_stem.map(|app| &app.app_id),
            "suffix-insensitive lookup returned a different app"
        );
        assert!(
            catalog.get("missing").is_none(),
            "unknown id unexpectedly resolved"
        );
    }

    #[test]
    fn unreviewed_gui_without_profile_is_hidden() {
        let catalog = catalog(vec![discovered("helper-gui", "/usr/bin/helper-gui", "gui")]);
        let Some(app) = catalog.get("helper-gui") else {
            panic!("discovered app should be retained in the catalog");
        };
        assert_eq!(app.visibility(), AppVisibility::Hidden);
        assert!(
            !catalog
                .list(AppListScope::Catalog)
                .iter()
                .any(|listed| listed.app_id == "helper-gui"),
            "unreviewed GUI app without profile must be suppressed from catalog"
        );
    }

    #[test]
    fn core_apps_appear_exactly_once_in_catalog() {
        let apps = catalog(Vec::new()).list(AppListScope::Catalog);
        for expected in ["terminal", "files", "safari", "activity"] {
            let count = apps.iter().filter(|app| app.app_id == expected).count();
            assert_eq!(count, 1, "core app {expected} must appear exactly once");
        }
    }

    #[test]
    fn results_are_sorted_by_name() {
        let names: Vec<String> = catalog(Vec::new())
            .list(AppListScope::Catalog)
            .into_iter()
            .map(|app| app.name)
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }
}
