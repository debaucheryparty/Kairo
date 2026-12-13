//! Routing guarantees for host application resolution.
//!
//! These tests pin the rule that a terminal app is never classified as a
//! mobile surface stream, and that mobile streaming is only the documented
//! last-resort fallback for an unmatched GUI app.

use kairo_protocol::v1::{AppLaunchMode, AppOrigin, AppVisibility};

use super::resolve::{ResolvedApp, resolve_host_app};
use super::schema::{OsAppAdapterRule, OsAppLaunchMode, OsImageBundle, OsNativeScreen};
use crate::os_image::default_bundle;

fn mode(resolved: &ResolvedApp) -> AppLaunchMode {
    resolved.2
}

fn screen(resolved: &ResolvedApp) -> &str {
    &resolved.3
}

#[test]
fn terminal_app_resolves_to_native_terminal_not_mobile_stream() {
    let bundle = default_bundle();
    let terminal = resolve_host_app(&bundle, "xterm", Some("xterm"), &["Utility".into()], true);

    assert_eq!(mode(&terminal), AppLaunchMode::NativeTerminal);
    assert_eq!(screen(&terminal), OsNativeScreen::Terminal.as_str());
    assert_ne!(mode(&terminal), AppLaunchMode::MobileSurfaceStream);
}

#[test]
fn unowned_terminal_app_still_resolves_to_native_terminal() {
    // A terminal without confirmed package ownership previously fell through to
    // `MobileSurfaceStream`, which streamed a mobile viewport of a text app.
    let bundle = default_bundle();
    let terminal = resolve_host_app(&bundle, "xterm", None, &[], true);

    assert_eq!(mode(&terminal), AppLaunchMode::NativeTerminal);
    assert_eq!(screen(&terminal), OsNativeScreen::Terminal.as_str());
    assert_ne!(mode(&terminal), AppLaunchMode::MobileSurfaceStream);
    // Unowned entries stay hidden system utilities; only routing changed.
    assert_eq!(terminal.0, AppOrigin::SystemUtility);
    assert_eq!(terminal.1, AppVisibility::Hidden);
}

#[test]
fn terminal_app_never_matches_a_gui_adapter_rule() {
    // `codium` has a reviewed adapter rule flagged `is_terminal: Some(false)`.
    // A desktop entry that reports itself as a terminal must not inherit the
    // GUI rule just because its ID matches.
    let bundle = default_bundle();
    let terminal = resolve_host_app(&bundle, "codium", Some("codium"), &[], true);

    assert_ne!(mode(&terminal), AppLaunchMode::MobileSurfaceStream);
    assert_eq!(mode(&terminal), AppLaunchMode::NativeTerminal);
    assert_eq!(screen(&terminal), OsNativeScreen::Terminal.as_str());
}

#[test]
fn terminal_app_is_not_captured_by_a_category_only_stream_rule() {
    let mut bundle = default_bundle();
    bundle.app_adapter_rules.push(OsAppAdapterRule {
        id: "generic-gui".into(),
        desktop_ids: Vec::new(),
        package_names: Vec::new(),
        categories: vec!["Utility".into()],
        is_terminal: None,
        launch_mode: OsAppLaunchMode::MobileSurfaceStream,
        native_screen_id: None,
        adapter_profile: "generic-gui".into(),
    });

    let terminal = resolve_host_app(&bundle, "xterm", Some("xterm"), &["Utility".into()], true);

    assert_eq!(mode(&terminal), AppLaunchMode::NativeTerminal);
    assert_eq!(screen(&terminal), OsNativeScreen::Terminal.as_str());
}

#[test]
fn reviewed_browser_id_resolves_to_native_browser() {
    let bundle = default_bundle();
    let browser = resolve_host_app(
        &bundle,
        "google-chrome.desktop",
        Some("google-chrome-stable"),
        &["Network".into(), "WebBrowser".into()],
        false,
    );

    assert_eq!(mode(&browser), AppLaunchMode::NativeBrowser);
    assert_eq!(screen(&browser), OsNativeScreen::Safari.as_str());
    assert_eq!(browser.4, "chrome");
}

#[test]
fn known_gui_adapter_rules_never_stream() {
    let bundle = default_bundle();
    for id in [
        "chromium",
        "firefox",
        "org.kde.dolphin",
        "org.gnome.TextEditor",
        "gnome-system-monitor",
    ] {
        let resolved = resolve_host_app(&bundle, id, None, &[], false);
        assert_ne!(
            mode(&resolved),
            AppLaunchMode::MobileSurfaceStream,
            "{id} unexpectedly resolved to a mobile surface stream"
        );
    }
}

#[test]
fn unknown_gui_app_streams_only_as_the_last_resort() {
    // Documented behaviour: an owned GUI app with no reviewed adapter rule and
    // no native screen has nothing to render natively, so it streams.
    let bundle = default_bundle();
    let gui = resolve_host_app(&bundle, "unknown-app", Some("unknown-app"), &[], false);

    assert_eq!(gui.2, AppLaunchMode::MobileSurfaceStream);
    assert_eq!(screen(&gui), "");
    assert_eq!(gui.4, "");
}

#[test]
fn unknown_unowned_gui_app_is_hidden_system_utility_stream() {
    let bundle = default_bundle();
    let unowned = resolve_host_app(&bundle, "unknown-app", None, &[], false);

    assert_eq!(unowned.2, AppLaunchMode::MobileSurfaceStream);
    assert_eq!(unowned.3, "");
    assert_eq!(unowned.4, "");
}

#[test]
fn terminal_resolution_does_not_leak_mobile_viewport_defaults() {
    // The `MOBILE` viewport / user-agent defaults belong to streamed surfaces.
    // Native terminal resolution must report no adapter profile and pick the
    // terminal screen, so downstream code cannot select the mobile display.
    let bundle = default_bundle();
    let terminal = resolve_host_app(&bundle, "xterm", Some("xterm"), &[], true);

    assert_eq!(terminal.2, AppLaunchMode::NativeTerminal);
    assert_eq!(terminal.3, OsNativeScreen::Terminal.as_str());
    assert_eq!(terminal.4, "");
    assert_ne!(terminal.3, "");
}

#[test]
fn every_terminal_resolution_across_inputs_is_native_terminal() {
    let bundle = default_bundle();
    for package in [None, Some("xterm")] {
        for id in ["xterm", "alacritty", "wezterm", "google-chrome", "codium"] {
            for categories in [
                vec![],
                vec!["Utility".to_string()],
                vec!["Network".to_string()],
            ] {
                let resolved = resolve_host_app(&bundle, id, package, &categories, true);
                assert_eq!(
                    mode(&resolved),
                    AppLaunchMode::NativeTerminal,
                    "terminal route lost for id={id} package={package:?} categories={categories:?}"
                );
                assert_eq!(screen(&resolved), OsNativeScreen::Terminal.as_str());
            }
        }
    }
}
