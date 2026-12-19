# Code Signing Policy

Free code signing is provided by [SignPath.io](https://signpath.io/), with a certificate by [SignPath Foundation](https://signpath.org/) (application eligible under MIT open-source license).

## Team Roles & Approval Process

- **Authors & Maintainers**: Repository maintainers listed in GitHub repository settings are responsible for code review and approving pull requests.
- **Release Approvers**: Official release artifacts are triggered strictly by annotated version tags (`v*`) pushed by project maintainers with GitHub 2FA enabled.
- **Reproducible CI Builds**: All official release binaries (Windows NSIS installers, macOS Universal DMGs, standalone `fyt` CLI binaries, and `feiyutai-skill-v1.zip`) are built exclusively from this public GitHub repository using `.github/workflows/release.yml` on GitHub-hosted runners.
- **Zero Private Assets**: No private company endpoints, credentials, signing keys, or proprietary tool bundles are included in this repository or its release builds.

## Privacy Policy

Feiyutai is a local-first desktop host application. It does not collect telemetry, analytics, crash reports, or personal user data. Network requests are only performed when explicitly initiated by user-approved tools within their declared URL allowlists, or when the user checks for host updates against the configured HTTPS endpoint.
