//! Brings the active OS image's declared host apps into existence.
//!
//! An iOS app like Notes is a real `gedit` window on the host. If the image is
//! applied to a host where nothing is installed, every app icon is dead until
//! the user runs `apt install` by hand — for every new image. This module closes
//! that gap: the image declares candidate packages, and the agent installs the
//! first candidate the host's package manager can provide.
//!
//! Package installation shells out and can take minutes, so it never runs on an
//! async worker: callers get a `spawn_blocking` task and a report. Installs are
//! serialized, because two sessions asking at once would fight over the
//! package-manager lock.

use std::sync::{Arc, LazyLock};

use kairo_bridge::BridgeError;
use kairo_core::os_image::OsAppRequirement;
use kairo_core::{AppProvisionOutcome, AppProvisionStatus, AuthContext, CoreError, KairoCore};
use tokio::sync::Mutex;

static ENSURE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Outcome of one `EnsureApps` request, ready to be put on the wire.
pub(crate) struct EnsureReport {
    pub success: bool,
    pub message: String,
    pub outcomes: Vec<AppProvisionOutcome>,
    pub manager_name: String,
}

impl EnsureReport {
    fn failed(message: String, manager_name: String) -> Self {
        Self {
            success: false,
            message,
            outcomes: Vec::new(),
            manager_name,
        }
    }
}

/// Installs whatever the active image needs and the host does not have.
///
/// `app_ids` restricts the work to named system apps; empty means every
/// requirement. Callers pass the already-authenticated actor so the same
/// permission and audit rules as a manual install apply.
pub(crate) async fn ensure_image_apps(
    core: Arc<KairoCore>,
    app_ids: Vec<String>,
    auth: AuthContext,
) -> EnsureReport {
    // A second request waits here, then finds the packages present and turns
    // into a cheap "already installed" pass instead of a duplicate download.
    let _guard = ENSURE_LOCK.lock().await;

    let capabilities = core.system().capabilities();
    let manager_name = capabilities.package_manager_name.clone();
    if !capabilities.can_install_packages {
        return EnsureReport::failed(
            if manager_name.is_empty() {
                "this host has no supported package manager".to_string()
            } else {
                // Say what is missing, not just "cannot": the fix is elevation.
                format!(
                    "the {manager_name} package manager here cannot install packages; \
                     the agent is not elevated and has no passwordless sudo"
                )
            },
            manager_name,
        );
    }

    let image = match core.os_image().active_image() {
        Ok((_, image, _)) => image,
        Err(error) => return EnsureReport::failed(error.to_string(), manager_name),
    };
    let requirements: Vec<OsAppRequirement> = image
        .app_requirements
        .into_iter()
        .filter(|requirement| {
            app_ids.is_empty() || app_ids.iter().any(|id| id == &requirement.app_id)
        })
        .collect();
    if requirements.is_empty() {
        return EnsureReport {
            success: true,
            message: "the active image declares no host apps".to_string(),
            outcomes: Vec::new(),
            manager_name,
        };
    }

    let worker_core = Arc::clone(&core);
    let outcomes = tokio::task::spawn_blocking(move || {
        worker_core.packages().ensure_apps(&requirements, &auth)
    })
    .await
    .unwrap_or_else(|error| {
        Err(CoreError::Bridge(BridgeError::ExecutionFailed(format!(
            "app provisioning task failed: {error}"
        ))))
    });
    match outcomes {
        Ok(outcomes) => {
            let installed = outcomes
                .iter()
                .filter(|outcome| outcome.status == AppProvisionStatus::Installed)
                .count();
            let ready = outcomes
                .iter()
                .filter(|outcome| outcome.status == AppProvisionStatus::AlreadyInstalled)
                .count();
            let missing = outcomes.len() - installed - ready;
            EnsureReport {
                success: missing == 0,
                message: format!("{ready} ready, {installed} installed, {missing} missing"),
                outcomes,
                manager_name,
            }
        }
        Err(error) => EnsureReport::failed(error.to_string(), manager_name),
    }
}
