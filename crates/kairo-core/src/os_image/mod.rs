//! Declarative shell images and host-owned launcher bindings.

pub mod default_bundle;
pub mod registry;
pub mod resolve;
pub mod schema;
pub mod store;

#[cfg(test)]
mod resolve_tests;

pub use default_bundle::{DEFAULT_BUILD_NUMBER, DEFAULT_IMAGE_ID, DEFAULT_VERSION, default_bundle};
pub use registry::OsImageRegistry;
pub use resolve::{ResolvedApp, resolve_host_app};
pub use schema::{
    AssetMediaType, AssetRef, HostAppBinding, HostAppBindingOverlay, MAX_JSON_BYTES,
    OsAppAdapterRule, OsAppLaunchMode, OsAppRequirement, OsAppVisibility, OsHomeLayout,
    OsImageBundle, OsImageManifest, OsNativeScreen, OsPageBlueprint, OsPageComponent,
    OsPageComponentKind, OsSystemAppSpec, OsThemeSpec,
};
pub use store::OsImageStore;
