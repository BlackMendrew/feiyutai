# Code Signing Policy

Free code signing is provided by [SignPath.io](https://signpath.io/) (pending approval after `v0.1.0`), with a certificate by [SignPath Foundation](https://signpath.org/).

## Build & Release Process

- All official release binaries are built exclusively from this public repository using reproducible GitHub Actions workflows (`.github/workflows/release.yml`).
- Release artifacts are triggered only by signed/annotated version tags (`v*`) pushed by project maintainers with GitHub 2FA enabled.
- No private company endpoints, credentials, or proprietary bundles are included in this repository or its release builds.

## Privacy Policy

Feiyutai is a local-first desktop host application. It does not collect telemetry, analytics, or user data. Network requests are only performed when explicitly initiated by user-approved tools within their declared URL allowlists or when checking for host updates.
