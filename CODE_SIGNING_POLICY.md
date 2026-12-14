# Code Signing Policy

This policy describes how official releases of **Velo** (`dddream/velo`) are built, verified, and signed.

## Purpose

Official Windows releases of Velo (`velo.exe`) are distributed via [GitHub Releases](https://github.com/dddream/velo/releases). To protect users from tampering and verify build integrity:

- Every official release is built exclusively from public source code on GitHub-hosted Windows runners via [`.github/workflows/release.yml`](.github/workflows/release.yml).
- Every release publishes a `SHA256SUMS.txt` checksum and a cryptographic [GitHub Build Provenance Attestation](SECURITY.md#build-transparency--verification).
- We are applying to the [SignPath Foundation](https://signpath.org/) open-source code signing program. Once approved, official releases will be automatically signed in CI using SignPath.io with a certificate issued by the SignPath Foundation.

## Team Roles & Members

All code changes, release approvals, and signing approvals require Multi-Factor Authentication (MFA).

| Role | GitHub Account | Responsibilities |
| ---- | -------------- | ---------------- |
| **Author / Committer** | [@dddream](https://github.com/dddream) | Writes and merges source code changes to `main` |
| **Reviewer** | [@dddream](https://github.com/dddream) | Reviews release tags, CI test results, and release notes |
| **Approver** | [@dddream](https://github.com/dddream) | Approves signing requests for official tagged releases (`v*`) |

## Build & Signing Scope

- **Own Source Only**: Only binaries built directly from this repository's public Rust source code and Cargo dependency lockfile (`Cargo.lock`) are signed. No proprietary or pre-compiled third-party executables are signed.
- **Automated CI Only**: Developer machines never hold signing keys. Release artifacts are compiled and submitted for signing strictly from GitHub Actions running on tagged commits on `main`.
- **Zero Telemetry & Privacy**: Velo makes **zero** network requests, collects no analytics or personal data, and stores all settings locally in `config.toml`. See [SECURITY.md](SECURITY.md) for the full Privacy & Security policy.

## Attribution

Upon acceptance into the SignPath Foundation program, our homepage (`README.md`) and download pages (`GitHub Releases`) will display:

> Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).
