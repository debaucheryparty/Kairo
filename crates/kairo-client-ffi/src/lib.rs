uniffi::setup_scaffolding!();

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiClientVersion {
    pub protocol_version: u32,
    pub crate_version: String,
}

#[uniffi::export]
#[must_use]
pub fn kairo_ffi_version() -> FfiClientVersion {
    FfiClientVersion {
        protocol_version: 1,
        crate_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_version_reports_v1() {
        let v = kairo_ffi_version();
        assert_eq!(v.protocol_version, 1);
        assert!(!v.crate_version.is_empty());
    }
}
