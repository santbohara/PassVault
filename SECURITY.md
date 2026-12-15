# Security policy

## Reporting a vulnerability

Please **do not open a public issue** for a security problem.

Use GitHub's private reporting: on the repository page choose **Security → Report a vulnerability**.
Include what you found, how to reproduce it, and the version (`pvault --version`) if you can.

You can expect an acknowledgement within a few days. This is a small, spare-time project, so there is no
formal SLA, but anything that could expose vault contents is treated as the top priority.

## Scope

In scope: the file format and its handling, key derivation and encryption, memory handling of secrets,
anything that could make PassVault contact a network, and the release and build pipeline.

Out of scope: attacks that require a compromised operating system or malware already running as you
while the vault is unlocked (see [`docs/THREAT_MODEL.md`](docs/THREAT_MODEL.md)), and weak master
passwords.

## Supported versions

Only the latest release receives fixes while the project is below v1.0.0.

## Verifying releases

Every release has a `SHA256SUMS` file and a build-provenance attestation; see
[`docs/RELEASING.md`](docs/RELEASING.md).
