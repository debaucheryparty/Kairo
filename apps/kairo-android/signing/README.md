# Kairo OS Android Signing Keystore

`kairo-community-release.jks` is a **public community CI signing keystore** used to sign Kairo OS release APKs when repository signing secrets are not configured.

## Why this keystore exists

Android refuses to install an APK update over an existing installation if the signing certificate changes, and stock OEM installers (such as MIUI / HyperOS / ColorOS) and Play Protect reject unsigned or debug-signed release packages. Including a shared community keystore in-repo guarantees that all community and fork CI builds share a consistent, upgrade-compatible v1/v2/v3 APK signature out of the box.

## Community Keystore Details

- **Path:** `apps/kairo-android/signing/kairo-community-release.jks`
- **Format:** PKCS12 (`RSA 2048-bit`, validity `10000` days)
- **Alias:** `kairo-community`
- **Store / Key Password:** `kairo-community-release`
- **Subject (`dname`):** `CN=Kairo OS Community, OU=Kairo, O=Kairo Project`
- **SHA-256 Certificate Fingerprint:** `97:65:0C:0D:68:AD:1D:C3:87:85:0A:B3:1D:DD:C0:D6:17:1F:4C:8A:33:F8:CE:F5:0A:E5:F9:12:0C:E8:A6:5D`

> [!WARNING]
> Because this keystore and its passwords are public in this repository, **anyone can sign APKs with this certificate**. Do not rely on the community certificate as proof of publisher identity for official distribution channels.

## Overriding with Private Signing Secrets in CI

In `.github/workflows/android-ci.yml`, if `secrets.KAIRO_KEYSTORE_BASE64` is non-empty, CI decodes it and uses the following GitHub Actions secrets instead of `kairo-community-release.jks`:

- `KAIRO_KEYSTORE_BASE64` — Base64-encoded release keystore file
- `KAIRO_KEYSTORE_PASSWORD` — Keystore password
- `KAIRO_KEY_ALIAS` — Signing key alias
- `KAIRO_KEY_PASSWORD` — Signing key password
