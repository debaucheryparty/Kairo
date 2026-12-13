//! Bounded HTTPS transport for declarative OS images.

use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use crate::{CoreError, sha256_hex};

use super::schema::{
    AssetMediaType, AssetRef, MAX_JSON_BYTES, OsImageBundle, OsImageManifest, invalid,
};

#[derive(Clone)]
pub struct OsImageRegistry {
    manifest_url: Option<String>,
    agent: ureq::Agent,
}

pub(super) struct DownloadedManifest {
    pub manifest: OsImageManifest,
    pub bytes: Vec<u8>,
    pub digest: String,
}

pub(super) struct DownloadedImage {
    pub manifest: DownloadedManifest,
    pub image: Vec<u8>,
    pub assets: Vec<Vec<u8>>,
}

impl OsImageRegistry {
    #[must_use]
    pub fn new(manifest_url: Option<String>) -> Self {
        Self {
            manifest_url,
            agent: ureq::AgentBuilder::new()
                .https_only(true)
                .redirects(0)
                .try_proxy_from_env(false)
                .timeout_connect(Duration::from_secs(5))
                .timeout(Duration::from_secs(15))
                .resolver(resolve_public)
                .build(),
        }
    }

    pub(super) fn manifest(
        &self,
        override_url: &str,
    ) -> Result<Option<DownloadedManifest>, CoreError> {
        let url = if override_url.is_empty() {
            self.manifest_url.as_deref().filter(|url| !url.is_empty())
        } else {
            Some(override_url)
        };
        let Some(url) = url else { return Ok(None) };
        let bytes = self.fetch(url, "application/json", MAX_JSON_BYTES)?;
        let manifest = OsImageManifest::from_json(&bytes)?;
        let digest = sha256_hex(&bytes);
        Ok(Some(DownloadedManifest {
            manifest,
            bytes,
            digest,
        }))
    }

    pub(super) fn image(&self, manifest: DownloadedManifest) -> Result<DownloadedImage, CoreError> {
        let image = self.asset(&manifest.manifest.image)?;
        OsImageBundle::from_json(&image)?.validate_manifest(&manifest.manifest)?;
        let assets = manifest
            .manifest
            .assets
            .iter()
            .map(|asset| self.asset(asset))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(DownloadedImage {
            manifest,
            image,
            assets,
        })
    }

    fn asset(&self, asset: &AssetRef) -> Result<Vec<u8>, CoreError> {
        let url = asset
            .url
            .as_deref()
            .ok_or_else(|| invalid("registry asset has no HTTPS URL"))?;
        let media_type = match asset.media_type {
            AssetMediaType::Json => "application/json",
            AssetMediaType::Png => "image/png",
            AssetMediaType::Jpeg => "image/jpeg",
            AssetMediaType::Webp => "image/webp",
        };
        let bytes = self.fetch(url, media_type, asset.size_bytes as usize)?;
        verify_asset(asset, &bytes)?;
        Ok(bytes)
    }

    fn fetch(&self, url: &str, media_type: &str, limit: usize) -> Result<Vec<u8>, CoreError> {
        validate_https_url(url)?;
        let response = self
            .agent
            .get(url)
            .set("Accept", media_type)
            .set("Accept-Encoding", "identity")
            .call()
            .map_err(|error| {
                let message = match error {
                    ureq::Error::Status(status, _) => {
                        format!("OS image registry returned HTTP {status}")
                    }
                    ureq::Error::Transport(error) => {
                        format!("OS image registry transport error: {}", error.kind())
                    }
                };
                io::Error::other(message)
            })?;
        if response.status() != 200 {
            return Err(io::Error::other(format!(
                "unexpected OS image registry HTTP status {}",
                response.status()
            ))
            .into());
        }
        read_bounded(response.into_reader(), limit)
    }
}

pub(super) fn read_bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>, CoreError> {
    let mut bytes = Vec::new();
    reader.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("OS image object exceeds its size limit"));
    }
    Ok(bytes)
}

pub(super) fn verify_asset(asset: &AssetRef, bytes: &[u8]) -> Result<(), CoreError> {
    if bytes.len() as u64 != asset.size_bytes || sha256_hex(bytes) != asset.digest_hex {
        return Err(invalid(
            "OS image asset size or SHA-256 digest does not match",
        ));
    }
    let valid_media = match asset.media_type {
        AssetMediaType::Json => true,
        AssetMediaType::Png => {
            bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")
                && bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
        }
        AssetMediaType::Jpeg => bytes.starts_with(b"\xff\xd8\xff") && bytes.ends_with(b"\xff\xd9"),
        AssetMediaType::Webp => {
            bytes.starts_with(b"RIFF")
                && bytes
                    .get(4..8)
                    .and_then(|size| <[u8; 4]>::try_from(size).ok())
                    .is_some_and(|size| u32::from_le_bytes(size) as usize == bytes.len() - 8)
                && matches!(
                    bytes.get(8..16),
                    Some(b"WEBPVP8 " | b"WEBPVP8L" | b"WEBPVP8X")
                )
        }
    };
    if !valid_media {
        return Err(invalid(
            "OS image asset does not match its declared raster format",
        ));
    }
    Ok(())
}

pub(super) fn validate_https_url(url: &str) -> Result<(), CoreError> {
    let valid = url.strip_prefix("https://").is_some_and(|rest| {
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        !authority.is_empty()
            && authority
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'))
    }) && url.len() <= 2048
        && !url
            .bytes()
            .any(|b| !b.is_ascii_graphic() || matches!(b, b'\\' | b'#' | b'<' | b'>'));
    if !valid {
        return Err(invalid(
            "OS image URLs must use HTTPS without credentials or fragments",
        ));
    }
    Ok(())
}

/// Only connect to public addresses, including for hostnames controlled by
/// a registry. ureq connects directly to these addresses after this lookup.
fn resolve_public(host: &str) -> io::Result<Vec<SocketAddr>> {
    let addresses: Vec<_> = host.to_socket_addrs()?.collect();
    if addresses.is_empty() || addresses.iter().any(|address| !public_ip(address.ip())) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "OS image registry requires public addresses",
        ));
    }
    Ok(addresses)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_ipv4(ip),
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..0x4000).contains(&a)
                && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
                && !matches!(a, 0x2002 | 0x3fff)
        }
    }
}

fn public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && a != 0
        && a < 224
        && !(a == 100 && (64..128).contains(&b))
        && !(a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
        && !(a == 198 && matches!(b, 18 | 19))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricts_urls_and_resolved_addresses() {
        assert!(validate_https_url("https://releases.example.com/image.json?v=1").is_ok());
        for bad in [
            "http://example.com",
            "file:///image.json",
            "https://user@example.com",
            "https:///image.json",
            "https://example.com\\@127.0.0.1",
            "https://example.com/#fragment",
        ] {
            assert!(validate_https_url(bad).is_err(), "{bad}");
        }
        for bad in [
            "127.0.0.1:443",
            "169.254.169.254:443",
            "100.100.100.200:443",
            "[::ffff:7f00:1]:443",
            "[::1]:443",
        ] {
            assert!(resolve_public(bad).is_err(), "{bad}");
        }
    }
}
