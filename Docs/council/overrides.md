# Council overrides

A council override is only valid if it is written here, with the reviewer, the
finding it suppresses, and the deadline for fixing it. `COUNCIL_OVERRIDE=1`
without an entry below is a breach, not an exception.

| Date | Commit | Overridden finding | Reason | Owner | Fix by |
|---|---|---|---|---|---|
| 2026-12-13 | 60c04b6 | `rule-book/no-secret` at `apps/kairo-android/app/build.gradle.kts` | The in-repo community keystore is a public distribution certificate. Its password is published on purpose in `apps/kairo-android/signing/README.md` so anyone can build an installable, mutually-compatible APK; it protects nothing. `rule-book` cannot distinguish a published signing password from a leaked credential, so this one finding is overridden rather than hidden. Any *other* credential in that file still blocks. | aikyaam | permanent by design; re-review if the keystore is ever replaced |
