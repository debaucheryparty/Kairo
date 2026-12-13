use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::common::CommandRunner;
use crate::error::BridgeError;
use crate::traits::PackageDesktopEntry;

use super::validate_package_name;

pub(super) fn query(
    runner: &dyn CommandRunner,
    program: &str,
    operation: &str,
    package_name: &str,
) -> Result<Vec<PackageDesktopEntry>, BridgeError> {
    validate_package_name(package_name)?;
    let output = runner.run(
        program,
        &[operation, "--", package_name],
        Duration::from_secs(10),
        &[("LC_ALL", "C")],
    )?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(BridgeError::ExecutionFailed(format!(
            "{program} {operation} failed for {package_name}: {}",
            stderr.trim()
        )));
    }

    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|path| path.join(".local/share/applications"));
    let roots = [
        Some(Path::new("/usr/share/applications")),
        Some(Path::new("/usr/local/share/applications")),
        home.as_deref(),
    ];
    let stdout = String::from_utf8_lossy(&output.stdout);
    let entries = stdout
        .lines()
        .filter_map(|line| {
            let line = if program == "pacman" && !line.starts_with('/') {
                let (owner, path) = line.split_once(' ')?;
                (owner == package_name).then_some(path)?
            } else {
                line
            };
            let path = Path::new(line);
            let relative = roots
                .iter()
                .flatten()
                .find_map(|root| path.strip_prefix(root).ok())?;
            if relative.extension()? != "desktop" {
                return None;
            }
            let components = relative
                .components()
                .map(|component| match component {
                    Component::Normal(part) => part.to_str(),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            let filename = components.join("-");
            let desktop_id = filename.strip_suffix(".desktop")?;
            if desktop_id.is_empty() || desktop_id.chars().any(char::is_control) {
                return None;
            }
            Some(PackageDesktopEntry {
                desktop_id: desktop_id.to_string(),
                path: path.to_path_buf(),
            })
        })
        .collect::<BTreeSet<_>>();
    Ok(entries.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::MockCommandRunner;

    #[test]
    fn package_query_filters_and_deduplicates_owned_launchers() -> Result<(), BridgeError> {
        let runner = MockCommandRunner::new();
        runner.set_response(
            "pacman",
            "-Ql",
            0,
            b"test /usr/share/applications/editor.desktop\n\
              test /usr/share/applications/editor.desktop\n\
              test /usr/local/share/applications/sub/menu.desktop\n\
              test /usr/share/applications/../other/ignored.desktop\n\
              test /usr/share/applications-other/ignored.desktop\n\
              test /usr/share/applications/ignored.txt\n\
              other /usr/share/applications/unowned.desktop\n",
            b"",
        );
        let entries = query(&runner, "pacman", "-Ql", "test")?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].desktop_id, "editor");
        assert_eq!(entries[1].desktop_id, "sub-menu");
        assert!(query(&runner, "pacman", "-Ql", "--help").is_err());
        Ok(())
    }
}
