# Security Policy

## Reporting a vulnerability

Please **do not** open a public issue. Report vulnerabilities privately via
[GitHub Security Advisories](https://github.com/collide2954/dataworks/security/advisories/new).
We aim to acknowledge reports within 3 business days and to ship a fix or
mitigation within 30 days for confirmed issues.

## Supported versions

Until 1.0, only the latest release receives security fixes.

## Hardening in this codebase

- `unsafe` is forbidden in every crate except `dataworks-platform` (OS FFI);
  each `unsafe` block there requires a `// SAFETY:` justification (clippy-enforced).
- `cargo deny` checks advisories, licenses and dependency sources on every PR.
- The DataWorks Engine Protocol caps frame sizes (256 MiB) before allocating, and
  its decoder is property-tested against arbitrary input.
