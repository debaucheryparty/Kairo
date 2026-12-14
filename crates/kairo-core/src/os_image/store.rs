//! Persistent image revisions. The state pointer is the commit point for both
//! the image and its host bindings. Content and revision metadata are immutable.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use kairo_protocol::v1::{
    ApplyOsImageUpdateRequest, ApplyOsImageUpdateResponse, CheckOsImageUpdateRequest,
    CheckOsImageUpdateResponse, GetOsImageRequest, GetOsImageResponse, OsImageBlobChunk,
    OsImageSnapshot,
};
use serde::{Deserialize, Serialize};

use crate::{CoreError, sha256_hex};

use super::default_bundle::{DEFAULT_BUILD_NUMBER, DEFAULT_VERSION, default_bundle};
use super::registry::{DownloadedImage, OsImageRegistry, read_bounded, verify_asset};
use super::schema::{
    AssetMediaType, AssetRef, HostAppBindingOverlay, MAX_JSON_BYTES, OsImageBundle,
    OsImageManifest, SCHEMA_VERSION, invalid, parse_json, serialize_json, validate_digest,
};

const MAX_CHUNK_BYTES: usize = 256 * 1024;
const DEFAULT_CHUNK_BYTES: usize = 64 * 1024;

/// Synchronous storage and registry access. Async callers can run these
/// operations on a blocking worker.
pub struct OsImageStore {
    root: PathBuf,
    registry: OsImageRegistry,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    revision: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Revision {
    generation: u64,
    manifest_digest: String,
    upstream_manifest_digest: String,
    bindings_digest: String,
    build_high_water: u64,
    updated_at_ms: u64,
}

struct Active {
    revision: Revision,
    manifest: OsImageManifest,
    image: OsImageBundle,
    bindings: HostAppBindingOverlay,
    snapshot: OsImageSnapshot,
}

impl OsImageStore {
    /// Open this managed root on first use. Persistent data lives in its
    /// `os-image` directory. A registry can be configured at startup with
    /// `KAIRO_OS_IMAGE_MANIFEST_URL`.
    #[must_use]
    pub fn new(managed_root: impl AsRef<Path>) -> Self {
        Self::with_registry(
            managed_root,
            OsImageRegistry::new(std::env::var("KAIRO_OS_IMAGE_MANIFEST_URL").ok()),
        )
    }

    #[must_use]
    pub fn with_registry(managed_root: impl AsRef<Path>, registry: OsImageRegistry) -> Self {
        Self {
            root: managed_root.as_ref().join("os-image"),
            registry,
        }
    }

    pub fn snapshot(&self) -> Result<OsImageSnapshot, CoreError> {
        let _lock = self.lock()?;
        Ok(self.active()?.snapshot)
    }

    /// Return the validated image and bindings from one revision.
    pub fn active_image(
        &self,
    ) -> Result<(OsImageSnapshot, OsImageBundle, HostAppBindingOverlay), CoreError> {
        let _lock = self.lock()?;
        let active = self.active()?;
        Ok((active.snapshot, active.image, active.bindings))
    }

    pub fn get(&self, request: &GetOsImageRequest) -> Result<GetOsImageResponse, CoreError> {
        let _lock = self.lock()?;
        let active = self.active()?;
        if !request.asset_digest_hex.is_empty() {
            return Ok(GetOsImageResponse {
                chunk: Some(self.asset_chunk(&active.manifest, request)?),
                ..GetOsImageResponse::default()
            });
        }
        let unchanged = active.snapshot.revision == request.if_none_match_revision;
        Ok(GetOsImageResponse {
            unchanged,
            snapshot: (!unchanged).then_some(active.snapshot),
            chunk: None,
        })
    }

    pub fn check_update(
        &self,
        request: &CheckOsImageUpdateRequest,
    ) -> Result<CheckOsImageUpdateResponse, CoreError> {
        let active = {
            let _lock = self.lock()?;
            self.active()?
        };
        check_image_id(&request.image_id, &active.manifest.image_id)?;
        let Some(candidate) = self.registry.manifest(&request.manifest_url)? else {
            return Ok(CheckOsImageUpdateResponse {
                status: "not_configured".into(),
                active_manifest_digest: active.snapshot.manifest_digest_hex,
                ..CheckOsImageUpdateResponse::default()
            });
        };
        check_image_id(&candidate.manifest.image_id, &active.manifest.image_id)?;
        let status = if candidate.digest == active.revision.upstream_manifest_digest {
            "up_to_date"
        } else if candidate.manifest.build_number <= active.revision.build_high_water {
            "rollback_blocked"
        } else if request.client_version_code < candidate.manifest.min_client_version_code {
            "client_update_required"
        } else {
            "update_available"
        };
        Ok(CheckOsImageUpdateResponse {
            status: status.into(),
            active_manifest_digest: active.snapshot.manifest_digest_hex,
            candidate_version: candidate.manifest.version,
            candidate_build_number: candidate.manifest.build_number,
            candidate_release_notes: candidate.manifest.release_notes,
            candidate_manifest_digest: candidate.digest,
        })
    }

    /// Apply a downloaded revision or a full replacement for the active
    /// declarative bundle. Custom images inherit the active build and assets.
    ///
    /// Updates compare the expected active manifest digest before committing.
    /// Replays of an already-active candidate are idempotent.
    pub fn apply_custom_overlay_or_update(
        &self,
        request: &ApplyOsImageUpdateRequest,
    ) -> Result<ApplyOsImageUpdateResponse, CoreError> {
        if !request.custom_image_json.is_empty() {
            return self.apply_custom(request);
        }
        validate_digest(&request.candidate_manifest_digest)?;
        {
            let _lock = self.lock()?;
            let active = self.active()?;
            check_image_id(&request.image_id, &active.manifest.image_id)?;
            if request.candidate_manifest_digest == active.revision.manifest_digest {
                return Ok(apply_response(active.snapshot, true));
            }
            check_expected(request, &active)?;
            if request.candidate_manifest_digest == active.revision.upstream_manifest_digest {
                let manifest = self.read_manifest(&request.candidate_manifest_digest)?;
                for asset in &manifest.assets {
                    self.read_asset(asset)?;
                }
                let snapshot = self.publish(&Revision {
                    manifest_digest: request.candidate_manifest_digest.clone(),
                    ..next_revision(&active.revision)?
                })?;
                return Ok(apply_response(snapshot, false));
            }
        }

        let manifest = self
            .registry
            .manifest(&request.manifest_url)?
            .ok_or_else(|| invalid("no OS image registry is configured"))?;
        if manifest.digest != request.candidate_manifest_digest {
            return Err(invalid(
                "OS image registry manifest differs from the selected candidate",
            ));
        }
        {
            let _lock = self.lock()?;
            let active = self.active()?;
            check_image_id(&manifest.manifest.image_id, &active.manifest.image_id)?;
            if manifest.digest == active.revision.manifest_digest {
                return Ok(apply_response(active.snapshot, true));
            }
            check_expected(request, &active)?;
            check_build(manifest.manifest.build_number, &active.revision)?;
        }
        let download = self.registry.image(manifest)?;
        self.apply_download(request, download)
    }

    /// Serialize a local read-modify-write so competing package operations
    /// cannot overwrite each other's changes.
    pub fn update_host_bindings(
        &self,
        update: impl FnOnce(&mut HostAppBindingOverlay) -> Result<(), CoreError>,
    ) -> Result<OsImageSnapshot, CoreError> {
        let _lock = self.lock()?;
        let mut active = self.active()?;
        update(&mut active.bindings)?;
        active.bindings.validate()?;
        active
            .bindings
            .bindings
            .sort_by(|a, b| a.binding_id.cmp(&b.binding_id));
        let bytes = serialize_json(&active.bindings)?;
        let digest = sha256_hex(&bytes);
        if digest == active.revision.bindings_digest {
            return Ok(active.snapshot);
        }
        self.stage_object(&digest, &bytes)?;
        self.publish(&Revision {
            bindings_digest: digest,
            ..next_revision(&active.revision)?
        })
    }

    fn apply_custom(
        &self,
        request: &ApplyOsImageUpdateRequest,
    ) -> Result<ApplyOsImageUpdateResponse, CoreError> {
        if !request.manifest_url.is_empty() {
            return Err(invalid(
                "an OS image update cannot specify both custom JSON and a registry URL",
            ));
        }
        let image = OsImageBundle::from_json(request.custom_image_json.as_bytes())?;
        let _lock = self.lock()?;
        let active = self.active()?;
        check_image_id(&request.image_id, &active.manifest.image_id)?;
        image.validate_manifest(&active.manifest)?;
        if image == active.image {
            check_candidate(request, &active.revision.manifest_digest)?;
            return Ok(apply_response(active.snapshot, true));
        }

        let image_bytes = serialize_json(&image)?;
        let image_ref = local_image_ref(&image_bytes);
        let manifest = OsImageManifest {
            image: image_ref,
            ..active.manifest
        };
        let manifest_bytes = serialize_json(&manifest)?;
        let manifest_digest = sha256_hex(&manifest_bytes);
        check_candidate(request, &manifest_digest)?;
        check_expected_digest(
            &request.expected_active_manifest_digest,
            &active.revision.manifest_digest,
        )?;
        self.stage_object(&manifest.image.digest_hex, &image_bytes)?;
        self.stage_object(&manifest_digest, &manifest_bytes)?;
        let snapshot = self.publish(&Revision {
            manifest_digest,
            ..next_revision(&active.revision)?
        })?;
        Ok(apply_response(snapshot, false))
    }

    fn apply_download(
        &self,
        request: &ApplyOsImageUpdateRequest,
        download: DownloadedImage,
    ) -> Result<ApplyOsImageUpdateResponse, CoreError> {
        let _lock = self.lock()?;
        let active = self.active()?;
        let manifest = &download.manifest.manifest;
        check_image_id(&request.image_id, &active.manifest.image_id)?;
        check_image_id(&manifest.image_id, &active.manifest.image_id)?;
        check_candidate(request, &download.manifest.digest)?;
        if download.manifest.digest == active.revision.manifest_digest {
            return Ok(apply_response(active.snapshot, true));
        }
        check_expected(request, &active)?;
        check_build(manifest.build_number, &active.revision)?;

        verify_asset(&manifest.image, &download.image)?;
        OsImageBundle::from_json(&download.image)?.validate_manifest(manifest)?;
        if manifest.assets.len() != download.assets.len() {
            return Err(invalid("OS image download is missing assets"));
        }
        for (asset, bytes) in manifest.assets.iter().zip(&download.assets) {
            verify_asset(asset, bytes)?;
            self.stage_object(&asset.digest_hex, bytes)?;
        }
        self.stage_object(&manifest.image.digest_hex, &download.image)?;
        self.stage_object(&download.manifest.digest, &download.manifest.bytes)?;
        let snapshot = self.publish(&Revision {
            manifest_digest: download.manifest.digest.clone(),
            upstream_manifest_digest: download.manifest.digest,
            build_high_water: manifest.build_number,
            ..next_revision(&active.revision)?
        })?;
        Ok(apply_response(snapshot, false))
    }

    fn lock(&self) -> Result<File, CoreError> {
        fs::create_dir_all(&self.root)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(self.root.join(".lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn active(&self) -> Result<Active, CoreError> {
        let state = match File::open(self.root.join("state.json")) {
            Ok(file) => parse_json::<State>(&read_bounded(file, MAX_JSON_BYTES)?)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.initialize()?;
                let file = File::open(self.root.join("state.json"))?;
                parse_json::<State>(&read_bounded(file, MAX_JSON_BYTES)?)?
            }
            Err(error) => return Err(error.into()),
        };
        let active = self.read_revision(&state.revision)?;
        self.refresh_bindings(&active.snapshot.bindings_json);
        Ok(active)
    }

    fn initialize(&self) -> Result<(), CoreError> {
        let image = default_bundle();
        image.validate()?;
        let image_bytes = serialize_json(&image)?;
        let manifest = OsImageManifest {
            schema_version: SCHEMA_VERSION,
            image_id: image.image_id,
            version: DEFAULT_VERSION.into(),
            build_number: DEFAULT_BUILD_NUMBER,
            min_client_version_code: 0,
            release_notes: "Embedded iOS 18 Liquid shell configuration.".into(),
            image: local_image_ref(&image_bytes),
            assets: Vec::new(),
        };
        let manifest_bytes = serialize_json(&manifest)?;
        let manifest_digest = sha256_hex(&manifest_bytes);
        let bindings = serialize_json(&HostAppBindingOverlay::default())?;
        let bindings_digest = sha256_hex(&bindings);
        self.stage_object(&manifest.image.digest_hex, &image_bytes)?;
        self.stage_object(&manifest_digest, &manifest_bytes)?;
        self.stage_object(&bindings_digest, &bindings)?;
        self.publish(&Revision {
            generation: 1,
            manifest_digest: manifest_digest.clone(),
            upstream_manifest_digest: manifest_digest,
            bindings_digest,
            build_high_water: DEFAULT_BUILD_NUMBER,
            updated_at_ms: now_ms(),
        })?;
        Ok(())
    }

    /// Validate the staged revision before switching the active state pointer.
    fn publish(&self, revision: &Revision) -> Result<OsImageSnapshot, CoreError> {
        let bytes = serialize_json(revision)?;
        let id = sha256_hex(&bytes);
        let dir = self.root.join("revisions");
        fs::create_dir_all(&dir)?;
        atomic_write(&dir.join(&id), &bytes)?;
        let active = self.read_revision(&id)?;
        atomic_write(
            &self.root.join("state.json"),
            &serialize_json(&State { revision: id })?,
        )?;
        self.refresh_bindings(&active.snapshot.bindings_json);
        Ok(active.snapshot)
    }

    fn read_revision(&self, id: &str) -> Result<Active, CoreError> {
        validate_digest(id)?;
        let bytes = verified_file(&self.root.join("revisions").join(id), id, MAX_JSON_BYTES)?;
        let revision: Revision = parse_json(&bytes)?;
        let manifest_bytes = self.read_object(&revision.manifest_digest, MAX_JSON_BYTES)?;
        let manifest = OsImageManifest::from_json(&manifest_bytes)?;
        if revision.generation == 0 || manifest.build_number != revision.build_high_water {
            return Err(invalid(
                "OS image revision and build high-water mark disagree",
            ));
        }
        validate_digest(&revision.upstream_manifest_digest)?;
        let image_bytes = self.read_asset(&manifest.image)?;
        let image = OsImageBundle::from_json(&image_bytes)?;
        image.validate_manifest(&manifest)?;
        let bindings_bytes = self.read_object(&revision.bindings_digest, MAX_JSON_BYTES)?;
        let bindings = HostAppBindingOverlay::from_json(&bindings_bytes)?;
        let snapshot = OsImageSnapshot {
            revision: id.into(),
            image_id: manifest.image_id.clone(),
            version: manifest.version.clone(),
            build_number: manifest.build_number,
            manifest_digest_hex: revision.manifest_digest.clone(),
            image_digest_hex: manifest.image.digest_hex.clone(),
            bindings_digest_hex: revision.bindings_digest.clone(),
            manifest_json: json_string(manifest_bytes)?,
            image_json: json_string(image_bytes)?,
            bindings_json: json_string(bindings_bytes)?,
            updated_at_ms: revision.updated_at_ms,
        };
        Ok(Active {
            revision,
            manifest,
            image,
            bindings,
            snapshot,
        })
    }

    fn refresh_bindings(&self, json: &str) {
        // The digest-addressed object in the active revision is authoritative.
        // Repair this convenience file after an interrupted write.
        let path = self.root.join("bindings.json");
        let existing = File::open(&path)
            .ok()
            .and_then(|file| read_bounded(file, MAX_JSON_BYTES).ok());
        if existing.as_deref() != Some(json.as_bytes())
            && let Err(error) = atomic_write(&path, json.as_bytes())
        {
            tracing::warn!(%error, "failed to refresh OS image bindings.json");
        }
    }

    fn read_manifest(&self, digest: &str) -> Result<OsImageManifest, CoreError> {
        OsImageManifest::from_json(&self.read_object(digest, MAX_JSON_BYTES)?)
    }

    fn read_asset(&self, asset: &AssetRef) -> Result<Vec<u8>, CoreError> {
        let bytes = read_bounded(
            File::open(self.object_path(&asset.digest_hex)?)?,
            asset.size_bytes as usize,
        )?;
        verify_asset(asset, &bytes)?;
        Ok(bytes)
    }

    fn read_object(&self, digest: &str, limit: usize) -> Result<Vec<u8>, CoreError> {
        verified_file(&self.object_path(digest)?, digest, limit)
    }

    fn stage_object(&self, digest: &str, bytes: &[u8]) -> Result<(), CoreError> {
        let path = self.object_path(digest)?;
        if sha256_hex(bytes) != digest {
            return Err(invalid("OS image object SHA-256 digest does not match"));
        }
        match File::open(&path) {
            Ok(file) => {
                if read_bounded(file, bytes.len())? != bytes {
                    return Err(invalid(
                        "stored OS image object SHA-256 digest does not match",
                    ));
                }
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                fs::create_dir_all(self.root.join("objects"))?;
                atomic_write(&path, bytes)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn object_path(&self, digest: &str) -> Result<PathBuf, CoreError> {
        validate_digest(digest)?;
        Ok(self.root.join("objects").join(digest))
    }

    fn asset_chunk(
        &self,
        manifest: &OsImageManifest,
        request: &GetOsImageRequest,
    ) -> Result<OsImageBlobChunk, CoreError> {
        validate_digest(&request.asset_digest_hex)?;
        let asset = manifest
            .assets
            .iter()
            .find(|asset| asset.digest_hex == request.asset_digest_hex)
            .ok_or_else(|| CoreError::NotFound("asset in the active OS image".into()))?;
        if request.offset > asset.size_bytes {
            return Err(invalid("OS image asset offset is out of bounds"));
        }
        let bytes = self.read_asset(asset)?;
        let start = request.offset as usize;
        let limit = if request.max_bytes == 0 {
            DEFAULT_CHUNK_BYTES
        } else {
            (request.max_bytes as usize).min(MAX_CHUNK_BYTES)
        };
        let end = (start + limit).min(bytes.len());
        Ok(OsImageBlobChunk {
            digest_hex: asset.digest_hex.clone(),
            offset: request.offset,
            data: bytes[start..end].to_vec(),
            eof: end == bytes.len(),
        })
    }
}

fn check_image_id(requested: &str, actual: &str) -> Result<(), CoreError> {
    if !requested.is_empty() && requested != actual {
        return Err(CoreError::NotFound(format!("OS image {requested}")));
    }
    Ok(())
}

fn check_expected(request: &ApplyOsImageUpdateRequest, active: &Active) -> Result<(), CoreError> {
    check_expected_digest(
        &request.expected_active_manifest_digest,
        &active.revision.manifest_digest,
    )
}

fn check_expected_digest(expected: &str, actual: &str) -> Result<(), CoreError> {
    validate_digest(expected)?;
    if expected != actual {
        return Err(CoreError::Conflict {
            expected: expected.into(),
            actual: actual.into(),
        });
    }
    Ok(())
}

fn check_candidate(request: &ApplyOsImageUpdateRequest, actual: &str) -> Result<(), CoreError> {
    if !request.candidate_manifest_digest.is_empty() && request.candidate_manifest_digest != actual
    {
        return Err(invalid("OS image candidate manifest digest does not match"));
    }
    Ok(())
}

fn check_build(build: u64, current: &Revision) -> Result<(), CoreError> {
    if build <= current.build_high_water {
        return Err(invalid(
            "OS image build must exceed the persistent build high-water mark",
        ));
    }
    Ok(())
}

fn next_revision(revision: &Revision) -> Result<Revision, CoreError> {
    Ok(Revision {
        generation: revision
            .generation
            .checked_add(1)
            .ok_or_else(|| invalid("OS image revision counter exhausted"))?,
        manifest_digest: revision.manifest_digest.clone(),
        upstream_manifest_digest: revision.upstream_manifest_digest.clone(),
        bindings_digest: revision.bindings_digest.clone(),
        build_high_water: revision.build_high_water,
        updated_at_ms: now_ms(),
    })
}

fn local_image_ref(bytes: &[u8]) -> AssetRef {
    AssetRef {
        digest_hex: sha256_hex(bytes),
        size_bytes: bytes.len() as u64,
        media_type: AssetMediaType::Json,
        url: None,
    }
}

fn apply_response(snapshot: OsImageSnapshot, already_active: bool) -> ApplyOsImageUpdateResponse {
    ApplyOsImageUpdateResponse {
        revision: snapshot.revision,
        active_manifest_digest: snapshot.manifest_digest_hex,
        already_active,
        version: snapshot.version,
        build_number: snapshot.build_number,
    }
}

fn verified_file(path: &Path, digest: &str, limit: usize) -> Result<Vec<u8>, CoreError> {
    let bytes = read_bounded(File::open(path)?, limit)?;
    if sha256_hex(&bytes) != digest {
        return Err(invalid(
            "stored OS image object SHA-256 digest does not match",
        ));
    }
    Ok(bytes)
}

fn json_string(bytes: Vec<u8>) -> Result<String, CoreError> {
    String::from_utf8(bytes).map_err(|_| invalid("OS image JSON must be UTF-8"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |value| value.as_millis() as u64)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| invalid("OS image path requires a parent directory"))?;
    let temp = parent.join(format!(
        ".staging-{}-{}-{}",
        std::process::id(),
        now_ms(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let staged = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = staged.and_then(|()| fs::rename(&temp, path)) {
        let _ = fs::remove_file(&temp);
        return Err(error.into());
    }
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_image::registry::DownloadedManifest;
    use crate::os_image::{DEFAULT_IMAGE_ID, HostAppBinding};

    const PNG: &[u8] =
        b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
        \0\0\0\x0dIDAT\x08\xd7\x63\xf8\xcf\xc0\xf0\x1f\0\x05\0\x01\xff\x89\x99\x3d\x1d\
        \0\0\0\0IEND\xaeB\x60\x82";

    fn test_store(root: &Path) -> OsImageStore {
        OsImageStore::with_registry(root, OsImageRegistry::new(None))
    }

    fn download(build: u64) -> Result<DownloadedImage, CoreError> {
        let asset = AssetRef {
            digest_hex: sha256_hex(PNG),
            size_bytes: PNG.len() as u64,
            media_type: AssetMediaType::Png,
            url: None,
        };
        let mut image = default_bundle();
        image.theme.wallpaper_asset_digest_hex = Some(asset.digest_hex.clone());
        let image = serialize_json(&image)?;
        let manifest = OsImageManifest {
            schema_version: SCHEMA_VERSION,
            image_id: DEFAULT_IMAGE_ID.into(),
            version: "18.5.0".into(),
            build_number: build,
            min_client_version_code: 1,
            release_notes: "New wallpaper".into(),
            image: local_image_ref(&image),
            assets: vec![asset],
        };
        let bytes = serialize_json(&manifest)?;
        let digest = sha256_hex(&bytes);
        Ok(DownloadedImage {
            manifest: DownloadedManifest {
                manifest,
                bytes,
                digest,
            },
            image,
            assets: vec![PNG.to_vec()],
        })
    }

    #[test]
    fn seeds_verified_objects_and_honors_revision_cache() -> Result<(), CoreError> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let (snapshot, image, bindings) = store.active_image()?;
        assert_eq!(snapshot.image_id, DEFAULT_IMAGE_ID);
        assert_eq!(snapshot.version, DEFAULT_VERSION);
        assert_eq!(snapshot.build_number, DEFAULT_BUILD_NUMBER);
        assert_eq!(image.system_apps.len(), 3);
        assert!(bindings.bindings.is_empty());
        assert_eq!(
            sha256_hex(snapshot.manifest_json.as_bytes()),
            snapshot.manifest_digest_hex
        );
        assert_eq!(
            sha256_hex(snapshot.image_json.as_bytes()),
            snapshot.image_digest_hex
        );
        assert_eq!(
            sha256_hex(snapshot.bindings_json.as_bytes()),
            snapshot.bindings_digest_hex
        );
        let response = store.get(&GetOsImageRequest {
            if_none_match_revision: snapshot.revision.clone(),
            ..GetOsImageRequest::default()
        })?;
        assert!(response.unchanged);
        assert!(response.snapshot.is_none());
        assert_eq!(test_store(root.path()).snapshot()?, snapshot);
        assert_eq!(
            store
                .check_update(&CheckOsImageUpdateRequest::default())?
                .status,
            "not_configured"
        );
        Ok(())
    }

    #[test]
    fn custom_overlay_preserves_build_and_supports_compare_and_swap_and_replay()
    -> Result<(), CoreError> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let (original, mut image, _) = store.active_image()?;
        image.theme.accent_color = "#AABBCD".into();
        let mut request = ApplyOsImageUpdateRequest {
            image_id: DEFAULT_IMAGE_ID.into(),
            expected_active_manifest_digest: original.manifest_digest_hex.clone(),
            custom_image_json: serde_json::to_string_pretty(&image)?,
            ..ApplyOsImageUpdateRequest::default()
        };
        let applied = store.apply_custom_overlay_or_update(&request)?;
        assert_ne!(applied.revision, original.revision);
        assert_eq!(applied.build_number, original.build_number);
        assert!(
            store
                .apply_custom_overlay_or_update(&request)?
                .already_active
        );

        image.theme.accent_color = "#00ABFF".into();
        request.custom_image_json = serde_json::to_string(&image)?;
        assert!(matches!(
            store.apply_custom_overlay_or_update(&request),
            Err(CoreError::Conflict { .. })
        ));
        assert_eq!(store.snapshot()?.revision, applied.revision);

        let restored = store.apply_custom_overlay_or_update(&ApplyOsImageUpdateRequest {
            expected_active_manifest_digest: applied.active_manifest_digest,
            candidate_manifest_digest: original.manifest_digest_hex,
            ..ApplyOsImageUpdateRequest::default()
        })?;
        assert_ne!(restored.revision, original.revision);
        assert_eq!(store.snapshot()?.image_json, original.image_json);
        Ok(())
    }

    #[test]
    fn ota_checks_candidate_assets_and_persisted_high_water() -> Result<(), CoreError> {
        let root = tempfile::tempdir()?;
        let store = test_store(root.path());
        let original = store.snapshot()?;
        let mut damaged = download(DEFAULT_BUILD_NUMBER + 1)?;
        damaged.assets[0].push(0);
        let request = ApplyOsImageUpdateRequest {
            expected_active_manifest_digest: original.manifest_digest_hex.clone(),
            candidate_manifest_digest: damaged.manifest.digest.clone(),
            ..ApplyOsImageUpdateRequest::default()
        };
        assert!(store.apply_download(&request, damaged).is_err());
        assert_eq!(store.snapshot()?, original);

        let applied = store.apply_download(&request, download(DEFAULT_BUILD_NUMBER + 1)?)?;
        let store = test_store(root.path());
        let asset_digest = sha256_hex(PNG);
        let mut get = GetOsImageRequest {
            asset_digest_hex: asset_digest,
            max_bytes: 12,
            ..GetOsImageRequest::default()
        };
        let first = store
            .get(&get)?
            .chunk
            .ok_or_else(|| invalid("expected a chunk"))?;
        assert_eq!(first.data, PNG[..12]);
        assert!(!first.eof);
        get.offset = first.data.len() as u64;
        get.max_bytes = u32::MAX;
        let last = store
            .get(&get)?
            .chunk
            .ok_or_else(|| invalid("expected a chunk"))?;
        assert_eq!(last.data, PNG[12..]);
        assert!(last.eof);
        get.offset = PNG.len() as u64 + 1;
        assert!(store.get(&get).is_err());
        get.asset_digest_hex = original.image_digest_hex;
        assert!(matches!(store.get(&get), Err(CoreError::NotFound(_))));

        let previous = download(DEFAULT_BUILD_NUMBER)?;
        let rollback = ApplyOsImageUpdateRequest {
            expected_active_manifest_digest: applied.active_manifest_digest,
            candidate_manifest_digest: previous.manifest.digest.clone(),
            ..ApplyOsImageUpdateRequest::default()
        };
        assert!(store.apply_download(&rollback, previous).is_err());
        assert_eq!(store.snapshot()?.revision, applied.revision);
        let path = store.object_path(&sha256_hex(PNG))?;
        fs::write(path, b"damaged")?;
        get.asset_digest_hex = sha256_hex(PNG);
        get.offset = 0;
        assert!(store.get(&get).is_err());
        Ok(())
    }

    #[test]
    fn serializes_bindings_and_repairs_interrupted_projection() -> Result<(), CoreError> {
        let root = tempfile::tempdir()?;
        let a = test_store(root.path());
        let b = test_store(root.path());
        let original = a.snapshot()?;
        std::thread::scope(|scope| -> Result<(), CoreError> {
            let left = scope.spawn(|| add_binding(&a, "firefox"));
            let right = scope.spawn(|| add_binding(&b, "vlc"));
            for result in [left.join(), right.join()] {
                result.map_err(|_| invalid("binding update worker failed"))??;
            }
            Ok(())
        })?;

        let (snapshot, _, bindings) = a.active_image()?;
        assert_eq!(snapshot.manifest_digest_hex, original.manifest_digest_hex);
        assert_ne!(snapshot.revision, original.revision);
        assert_eq!(bindings.bindings.len(), 2);
        assert_eq!(bindings.bindings[0].desktop_id, "firefox");
        assert_eq!(bindings.bindings[1].desktop_id, "vlc");
        let projection = a.root.join("bindings.json");
        fs::write(&projection, original.bindings_json)?;
        assert_eq!(test_store(root.path()).snapshot()?, snapshot);
        assert_eq!(fs::read_to_string(&projection)?, snapshot.bindings_json);
        assert_eq!(a.update_host_bindings(|_| Ok(()))?, snapshot);
        assert!(add_binding(&a, "firefox").is_err());
        assert_eq!(a.snapshot()?, snapshot);
        Ok(())
    }

    fn add_binding(store: &OsImageStore, name: &str) -> Result<OsImageSnapshot, CoreError> {
        store.update_host_bindings(|overlay| {
            overlay.bindings.push(HostAppBinding {
                binding_id: name.into(),
                desktop_id: name.into(),
                package_name: name.into(),
            });
            Ok(())
        })
    }
}
