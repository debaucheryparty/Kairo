//! Platform-independent classification of host desktop entries.

use kairo_protocol::v1::{AppLaunchMode, AppOrigin, AppVisibility};

use super::schema::{OsAppAdapterRule, OsAppLaunchMode, OsImageBundle, OsNativeScreen};

/// Origin, visibility, launch mode, native screen ID, and adapter profile.
pub type ResolvedApp = (AppOrigin, AppVisibility, AppLaunchMode, String, String);

pub(super) fn desktop_stem(id: &str) -> &str {
    id.strip_suffix(".desktop").unwrap_or(id)
}

/// Classify a discovered desktop entry. Supply its package name only when
/// ownership has been confirmed in the local host bindings.
#[must_use]
pub fn resolve_host_app(
    bundle: &OsImageBundle,
    desktop_id: &str,
    package_name: Option<&str>,
    categories: &[String],
    is_terminal: bool,
) -> ResolvedApp {
    let (origin, visibility) = if package_name.is_some() {
        (AppOrigin::UserInstalled, AppVisibility::Home)
    } else {
        (AppOrigin::Curated, AppVisibility::Library)
    };

    let matched_rule = bundle
        .app_adapter_rules
        .iter()
        .filter_map(|rule| {
            match_priority(rule, desktop_id, package_name, categories, is_terminal)
                .map(|priority| (priority, rule))
        })
        .fold(None, |best, candidate| match best {
            Some((priority, _)) if priority >= candidate.0 => best,
            _ => Some(candidate),
        });

    if let Some((_, rule)) = matched_rule {
        // A browser is shown in the browser surface; without a Safari tile the
        // host browser itself stays the entry, still routed as a browser.
        let native_browser = rule.adapter_profile == "safari" && !is_terminal;
        return (
            origin,
            if native_browser {
                AppVisibility::Home
            } else {
                visibility
            },
            rule.launch_mode.into(),
            rule.native_screen_id
                .map_or("", OsNativeScreen::as_str)
                .into(),
            rule.adapter_profile.clone(),
        );
    }

    // A desktop entry that declares itself a terminal is always a terminal,
    // even without confirmed package ownership. Streaming a mobile viewport
    // of a text application is never the right routing decision. Origin and
    // visibility keep their existing package-ownership classification.
    let (launch_mode, native_screen_id) = if is_terminal {
        (
            AppLaunchMode::NativeTerminal,
            OsNativeScreen::Terminal.as_str().into(),
        )
    } else {
        (AppLaunchMode::MobileSurfaceStream, String::new())
    };

    match package_name {
        Some(_) => (
            origin,
            visibility,
            launch_mode,
            native_screen_id,
            String::new(),
        ),
        None => (
            AppOrigin::SystemUtility,
            AppVisibility::Hidden,
            launch_mode,
            native_screen_id,
            String::new(),
        ),
    }
}

fn match_priority(
    rule: &OsAppAdapterRule,
    desktop_id: &str,
    package_name: Option<&str>,
    categories: &[String],
    is_terminal: bool,
) -> Option<u8> {
    if rule
        .is_terminal
        .is_some_and(|required| required != is_terminal)
    {
        return None;
    }
    // A mobile surface stream is never an acceptable route for a terminal
    // desktop entry, even when a generic rule matches by category or package.
    if is_terminal && rule.launch_mode == OsAppLaunchMode::MobileSurfaceStream {
        return None;
    }
    if rule
        .desktop_ids
        .iter()
        .any(|id| desktop_stem(id).eq_ignore_ascii_case(desktop_stem(desktop_id)))
    {
        return Some(3);
    }
    if package_name.is_some_and(|owned| {
        rule.package_names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(owned))
    }) {
        return Some(2);
    }
    if rule.categories.iter().any(|category| {
        categories
            .iter()
            .any(|present| present.eq_ignore_ascii_case(category))
    }) {
        return Some(1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_image::default_bundle;

    #[test]
    fn classifies_native_curated_owned_and_hidden_launchers() {
        let bundle = default_bundle();
        let browser = resolve_host_app(&bundle, "org.mozilla.firefox.desktop", None, &[], false);
        assert_eq!(
            browser,
            (
                AppOrigin::Curated,
                AppVisibility::Library,
                AppLaunchMode::NativeBrowser,
                "safari".into(),
                "firefox".into(),
            )
        );
        let editor = resolve_host_app(&bundle, "codium", Some("codium"), &[], false);
        assert_eq!(editor.0, AppOrigin::UserInstalled);
        assert_eq!(editor.1, AppVisibility::Home);
        assert_eq!(editor.2, AppLaunchMode::MobileSurfaceStream);
        let hidden = resolve_host_app(&bundle, "xterm", None, &[], true);
        assert_eq!(hidden.0, AppOrigin::SystemUtility);
        assert_eq!(hidden.1, AppVisibility::Hidden);
        let terminal = resolve_host_app(&bundle, "xterm", Some("xterm"), &[], true);
        assert_eq!(terminal.2, AppLaunchMode::NativeTerminal);
    }
}
