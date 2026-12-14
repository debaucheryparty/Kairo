use std::collections::{BTreeMap, BTreeSet};

use kairo_protocol::v1::{AppLaunchMode, AppVisibility};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::CoreError;

pub const MAX_JSON_BYTES: usize = 512 * 1024;
pub(super) const MAX_ASSET_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOTAL_ASSET_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsImageManifest {
    pub schema_version: u32,
    pub image_id: String,
    pub version: String,
    pub build_number: u64,
    #[serde(default)]
    pub min_client_version_code: u64,
    #[serde(default)]
    pub release_notes: String,
    pub image: AssetRef,
    #[serde(default)]
    pub assets: Vec<AssetRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetRef {
    pub digest_hex: String,
    pub size_bytes: u64,
    pub media_type: AssetMediaType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetMediaType {
    #[serde(rename = "application/json")]
    Json,
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/webp")]
    Webp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsImageBundle {
    pub schema_version: u32,
    pub image_id: String,
    pub theme: OsThemeSpec,
    pub home_layout: OsHomeLayout,
    pub system_apps: Vec<OsSystemAppSpec>,
    #[serde(default)]
    pub app_adapter_rules: Vec<OsAppAdapterRule>,
    /// Host packages this image needs. The agent installs anything missing when
    /// the image becomes active, so a new image does not leave every iOS app
    /// pointing at a host program the user has to install by hand.
    #[serde(default)]
    pub app_requirements: Vec<OsAppRequirement>,
    #[serde(default)]
    pub pages: Vec<OsPageBlueprint>,
}

/// A system app and the host packages that can back it.
///
/// Candidate order is preference order: the first candidate the host's package
/// manager can install wins, and any already-installed candidate satisfies the
/// requirement without touching the network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsAppRequirement {
    pub app_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_screen_id: Option<OsNativeScreen>,
    pub packages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsThemeSpec {
    pub accent_color: String,
    pub background_color: String,
    pub foreground_color: String,
    pub glass_color: String,
    pub wallpaper_gradient: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wallpaper_asset_digest_hex: Option<String>,
    pub icon_radius_dp: u16,
    pub panel_blur_dp: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsHomeLayout {
    pub columns: u8,
    pub rows: u8,
    pub app_ids: Vec<String>,
    pub dock_app_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsSystemAppSpec {
    pub app_id: String,
    pub name: String,
    pub native_screen_id: OsNativeScreen,
    pub launch_mode: OsAppLaunchMode,
    pub visibility: OsAppVisibility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_asset_digest_hex: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsAppAdapterRule {
    pub id: String,
    #[serde(default)]
    pub desktop_ids: Vec<String>,
    #[serde(default)]
    pub package_names: Vec<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_terminal: Option<bool>,
    pub launch_mode: OsAppLaunchMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_screen_id: Option<OsNativeScreen>,
    pub adapter_profile: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsAppVisibility {
    Home,
    Library,
    Hidden,
}

impl From<OsAppVisibility> for AppVisibility {
    fn from(visibility: OsAppVisibility) -> Self {
        match visibility {
            OsAppVisibility::Home => Self::Home,
            OsAppVisibility::Library => Self::Library,
            OsAppVisibility::Hidden => Self::Hidden,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsAppLaunchMode {
    NativeTerminal,
    NativeFiles,
    NativeBrowser,
    NativeUi,
    MobileSurfaceStream,
}

impl From<OsAppLaunchMode> for AppLaunchMode {
    fn from(mode: OsAppLaunchMode) -> Self {
        match mode {
            OsAppLaunchMode::NativeTerminal => Self::NativeTerminal,
            OsAppLaunchMode::NativeFiles => Self::NativeFiles,
            OsAppLaunchMode::NativeBrowser => Self::NativeBrowser,
            OsAppLaunchMode::NativeUi => Self::NativeUi,
            OsAppLaunchMode::MobileSurfaceStream => Self::MobileSurfaceStream,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OsNativeScreen {
    Hosts,
    Safari,
    Files,
    Terminal,
    Notes,
    Calculator,
    Appstore,
    Activity,
    Settings,
}

impl OsNativeScreen {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hosts => "hosts",
            Self::Safari => "safari",
            Self::Files => "files",
            Self::Terminal => "terminal",
            Self::Notes => "notes",
            Self::Calculator => "calculator",
            Self::Appstore => "appstore",
            Self::Activity => "activity",
            Self::Settings => "settings",
        }
    }

    #[must_use]
    pub const fn launch_mode(self) -> OsAppLaunchMode {
        match self {
            Self::Safari => OsAppLaunchMode::NativeBrowser,
            Self::Files => OsAppLaunchMode::NativeFiles,
            Self::Terminal => OsAppLaunchMode::NativeTerminal,
            _ => OsAppLaunchMode::NativeUi,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsPageBlueprint {
    pub id: String,
    pub title: String,
    pub components: Vec<OsPageComponent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OsPageComponent {
    pub kind: OsPageComponentKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsPageComponentKind {
    Heading,
    Text,
    AppLink,
    AppGrid,
    AppLibrary,
    HostList,
    SystemStatus,
}

/// Local package ownership data. Registry images cannot supply or change it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostAppBindingOverlay {
    pub bindings: Vec<HostAppBinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostAppBinding {
    pub binding_id: String,
    pub desktop_id: String,
    pub package_name: String,
}

pub(super) fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::InvalidArgument(message.into())
}

pub(super) fn parse_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, CoreError> {
    if bytes.len() > MAX_JSON_BYTES {
        return Err(invalid("OS image JSON exceeds 512 KiB"));
    }
    Ok(serde_json::from_slice(bytes)?)
}

pub(super) fn serialize_json<T: Serialize>(value: &T) -> Result<Vec<u8>, CoreError> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_JSON_BYTES {
        return Err(invalid("OS image JSON exceeds 512 KiB"));
    }
    Ok(bytes)
}

pub(super) fn validate_digest(digest: &str) -> Result<(), CoreError> {
    if digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(invalid("expected a lowercase SHA-256 digest"))
    }
}

fn validate_schema(version: u32) -> Result<(), CoreError> {
    if version != SCHEMA_VERSION {
        return Err(invalid(format!(
            "unsupported OS image schema version {version}"
        )));
    }
    Ok(())
}

fn validate_id(id: &str) -> Result<(), CoreError> {
    if !id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
    {
        return Err(invalid("invalid OS image identifier"));
    }
    Ok(())
}

fn validate_ids(ids: &[String], max: usize) -> Result<(), CoreError> {
    if ids.len() > max {
        return Err(invalid("too many OS image identifiers"));
    }
    let mut seen = BTreeSet::new();
    for id in ids {
        validate_id(id)?;
        if !seen.insert(id) {
            return Err(invalid("duplicate OS image identifier"));
        }
    }
    Ok(())
}

fn validate_text(text: &str, limit: usize, allow_empty: bool) -> Result<(), CoreError> {
    if text.len() > limit
        || (!allow_empty && text.trim().is_empty())
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(invalid("invalid OS image text length or characters"));
    }
    let lowercase = text.to_ascii_lowercase();
    if [
        "<",
        "&lt;",
        "&#",
        "javascript:",
        "vbscript:",
        "data:",
        "file:",
    ]
    .iter()
    .any(|marker| lowercase.contains(marker))
    {
        return Err(invalid("OS image text must be plain text"));
    }
    Ok(())
}

fn validate_color(color: &str) -> Result<(), CoreError> {
    if color
        .strip_prefix('#')
        .is_some_and(|hex| matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        Ok(())
    } else {
        Err(invalid("OS image colors must be #RRGGBB or #AARRGGBB"))
    }
}

fn validate_route(mode: OsAppLaunchMode, screen: Option<OsNativeScreen>) -> Result<(), CoreError> {
    if screen.map_or(
        OsAppLaunchMode::MobileSurfaceStream,
        OsNativeScreen::launch_mode,
    ) != mode
    {
        return Err(invalid(
            "OS image launch mode and native screen do not match",
        ));
    }
    Ok(())
}

impl AssetRef {
    pub fn validate(&self) -> Result<(), CoreError> {
        validate_digest(&self.digest_hex)?;
        let limit = if self.media_type == AssetMediaType::Json {
            MAX_JSON_BYTES
        } else {
            MAX_ASSET_BYTES
        };
        if self.size_bytes == 0 || self.size_bytes > limit as u64 {
            return Err(invalid("OS image asset size is out of bounds"));
        }
        if let Some(url) = &self.url {
            super::registry::validate_https_url(url)?;
        }
        Ok(())
    }
}

impl OsImageManifest {
    pub fn from_json(bytes: &[u8]) -> Result<Self, CoreError> {
        let manifest: Self = parse_json(bytes)?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        validate_schema(self.schema_version)?;
        validate_id(&self.image_id)?;
        validate_id(&self.version)?;
        validate_text(&self.release_notes, 8192, true)?;
        if self.build_number == 0
            || self.image.media_type != AssetMediaType::Json
            || self.assets.len() > 64
        {
            return Err(invalid("invalid OS image manifest build or asset list"));
        }
        self.image.validate()?;
        let mut seen = BTreeSet::from([&self.image.digest_hex]);
        let mut size = self.image.size_bytes;
        for asset in &self.assets {
            asset.validate()?;
            if asset.media_type == AssetMediaType::Json || !seen.insert(&asset.digest_hex) {
                return Err(invalid("OS image assets must be unique raster images"));
            }
            size += asset.size_bytes;
        }
        if size > MAX_TOTAL_ASSET_BYTES {
            return Err(invalid("OS image assets exceed 32 MiB total"));
        }
        Ok(())
    }
}

impl OsImageBundle {
    pub fn from_json(bytes: &[u8]) -> Result<Self, CoreError> {
        let image: Self = parse_json(bytes)?;
        image.validate()?;
        Ok(image)
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        validate_schema(self.schema_version)?;
        validate_id(&self.image_id)?;
        self.theme.validate()?;
        if !(1..=64).contains(&self.system_apps.len())
            || self.app_adapter_rules.len() > 128
            || self.pages.len() > 32
        {
            return Err(invalid(
                "OS image app, adapter or page count is out of bounds",
            ));
        }
        let mut apps = BTreeMap::new();
        for app in &self.system_apps {
            app.validate()?;
            if apps.insert(app.app_id.as_str(), app.visibility).is_some() {
                return Err(invalid("duplicate OS image system app"));
            }
        }
        self.home_layout.validate(&apps)?;
        let mut rules = BTreeSet::new();
        for rule in &self.app_adapter_rules {
            rule.validate()?;
            if !rules.insert(&rule.id) {
                return Err(invalid("duplicate OS image adapter rule"));
            }
        }
        let mut required = BTreeSet::new();
        for requirement in &self.app_requirements {
            requirement.validate(&apps)?;
            if !required.insert(requirement.app_id.as_str()) {
                return Err(invalid("duplicate OS image app requirement"));
            }
        }
        let mut pages = BTreeSet::new();
        for page in &self.pages {
            page.validate(&apps)?;
            if !pages.insert(&page.id) {
                return Err(invalid("duplicate OS image page"));
            }
        }
        Ok(())
    }

    pub(super) fn validate_manifest(&self, manifest: &OsImageManifest) -> Result<(), CoreError> {
        if self.image_id != manifest.image_id {
            return Err(invalid("OS image ID does not match its manifest"));
        }
        let assets: BTreeSet<_> = manifest
            .assets
            .iter()
            .map(|asset| &asset.digest_hex)
            .collect();
        for digest in self.theme.wallpaper_asset_digest_hex.iter().chain(
            self.system_apps
                .iter()
                .filter_map(|app| app.icon_asset_digest_hex.as_ref()),
        ) {
            if !assets.contains(digest) {
                return Err(invalid(
                    "OS image references an asset missing from its manifest",
                ));
            }
        }
        Ok(())
    }
}

impl OsThemeSpec {
    fn validate(&self) -> Result<(), CoreError> {
        if !(2..=4).contains(&self.wallpaper_gradient.len())
            || !(4..=64).contains(&self.icon_radius_dp)
            || self.panel_blur_dp > 64
        {
            return Err(invalid("OS image theme values are out of bounds"));
        }
        for color in [
            &self.accent_color,
            &self.background_color,
            &self.foreground_color,
            &self.glass_color,
        ]
        .into_iter()
        .chain(&self.wallpaper_gradient)
        {
            validate_color(color)?;
        }
        if let Some(digest) = &self.wallpaper_asset_digest_hex {
            validate_digest(digest)?;
        }
        Ok(())
    }
}

impl OsHomeLayout {
    fn validate(&self, apps: &BTreeMap<&str, OsAppVisibility>) -> Result<(), CoreError> {
        if !(2..=8).contains(&self.rows) || !(2..=8).contains(&self.columns) {
            return Err(invalid(
                "OS image home layout rows or columns are out of bounds",
            ));
        }
        let capacity = usize::from(self.rows) * usize::from(self.columns);
        if self.app_ids.len() > capacity || self.dock_app_ids.len() > usize::from(self.columns) {
            return Err(invalid("OS image home layout exceeds its capacity"));
        }
        let mut seen = BTreeSet::new();
        for id in self.app_ids.iter().chain(&self.dock_app_ids) {
            if apps.get(id.as_str()) != Some(&OsAppVisibility::Home) || !seen.insert(id) {
                return Err(invalid("OS image layout must reference unique Home apps"));
            }
        }
        Ok(())
    }
}

impl OsSystemAppSpec {
    fn validate(&self) -> Result<(), CoreError> {
        validate_id(&self.app_id)?;
        validate_text(&self.name, 128, false)?;
        validate_route(self.launch_mode, Some(self.native_screen_id))?;
        if let Some(digest) = &self.icon_asset_digest_hex {
            validate_digest(digest)?;
        }
        Ok(())
    }
}

impl OsAppAdapterRule {
    fn validate(&self) -> Result<(), CoreError> {
        validate_id(&self.id)?;
        validate_id(&self.adapter_profile)?;
        validate_ids(&self.desktop_ids, 32)?;
        validate_ids(&self.package_names, 32)?;
        validate_ids(&self.categories, 32)?;
        if self.desktop_ids.is_empty()
            && self.package_names.is_empty()
            && self.categories.is_empty()
        {
            return Err(invalid(
                "OS image adapter rule requires a desktop ID, package, or category",
            ));
        }
        validate_route(self.launch_mode, self.native_screen_id)
    }
}

impl OsAppRequirement {
    fn validate(&self, apps: &BTreeMap<&str, OsAppVisibility>) -> Result<(), CoreError> {
        validate_id(&self.app_id)?;
        if !apps.contains_key(self.app_id.as_str()) {
            return Err(invalid("OS image app requirement must name a system app"));
        }
        if self.packages.is_empty() {
            return Err(invalid(
                "OS image app requirement needs at least one package",
            ));
        }
        validate_ids(&self.packages, 8)
    }
}

impl OsPageBlueprint {
    fn validate(&self, apps: &BTreeMap<&str, OsAppVisibility>) -> Result<(), CoreError> {
        validate_id(&self.id)?;
        validate_text(&self.title, 128, false)?;
        if self.components.len() > 32 {
            return Err(invalid("too many components in OS image page"));
        }
        for component in &self.components {
            if let Some(label) = &component.label {
                validate_text(label, 512, false)?;
            }
            match (component.kind, component.app_id.as_deref()) {
                (OsPageComponentKind::AppLink, Some(id)) if apps.contains_key(id) => {}
                (OsPageComponentKind::AppLink, _) | (_, Some(_)) => {
                    return Err(invalid(
                        "OS image app links must reference an existing system app",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl HostAppBindingOverlay {
    pub fn from_json(bytes: &[u8]) -> Result<Self, CoreError> {
        let overlay: Self = parse_json(bytes)?;
        overlay.validate()?;
        Ok(overlay)
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        if self.bindings.len() > 1024 {
            return Err(invalid("too many OS image host app bindings"));
        }
        let mut binding_ids = BTreeSet::new();
        let mut desktop_ids = BTreeSet::new();
        for binding in &self.bindings {
            validate_id(&binding.binding_id)?;
            validate_id(&binding.desktop_id)?;
            validate_id(&binding.package_name)?;
            let normalized = super::resolve::desktop_stem(&binding.desktop_id).to_ascii_lowercase();
            if normalized.is_empty()
                || !binding_ids.insert(&binding.binding_id)
                || !desktop_ids.insert(normalized)
            {
                return Err(invalid("invalid or duplicate OS image host app binding"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_image::default_bundle;
    use serde_json::json;

    #[test]
    fn rejects_unknown_executable_fields_active_text_and_recursive_pages() -> Result<(), CoreError>
    {
        let original = serde_json::to_value(default_bundle())?;
        let mut with_exec = original.clone();
        with_exec["system_apps"][0]["exec"] = json!("/usr/bin/example");
        assert!(OsImageBundle::from_json(&serde_json::to_vec(&with_exec)?).is_err());

        let mut with_html = original.clone();
        with_html["pages"][0]["title"] = json!("&lt;script&gt;alert(1)&lt;/script&gt;");
        assert!(OsImageBundle::from_json(&serde_json::to_vec(&with_html)?).is_err());

        let mut recursive = original;
        recursive["pages"][0]["components"][0]["pages"] = json!([{"id": "home"}]);
        assert!(OsImageBundle::from_json(&serde_json::to_vec(&recursive)?).is_err());

        let mut oversized = serialize_json(&default_bundle())?;
        oversized.resize(MAX_JSON_BYTES + 1, b' ');
        assert!(OsImageBundle::from_json(&oversized).is_err());
        Ok(())
    }
}
