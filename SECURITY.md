# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in Feiyutai (such as a sandbox escape, signature bypass, credential leak, or path traversal in `.fyt` bundle handling), please do **not** open a public GitHub issue.

Instead, report it privately via GitHub Security Advisories on this repository. We will acknowledge receipt within 72 hours and work with you on a coordinated fix and disclosure timeline.

## Security Design Boundaries

- `.fyt` bundles are verified (Ed25519 signature over SHA-256 file manifest) before any script or resource is loaded.
- Bundle extraction enforces Zip Slip protection, symlink rejection, entry count limits (<= 200), per-file size limits (<= 10 MB), and total extracted size limits (<= 30 MB).
- Credentials (`secret`) are stored in the OS keychain and bound to explicit URL prefixes inside the host. Tool scripts never receive plaintext secret values.
- High-risk (Red) permissions are strictly blocked for untrusted / non-team-signed bundles.
