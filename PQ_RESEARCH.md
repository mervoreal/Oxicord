# Post-quantum MLS research (December 2026)

This document records the isolated Stage C2 research. It is not a production
security claim, an audit, or permission to deploy.

## Current verified baseline

- Main client E2EE: OpenMLS 0.8.3 with
  `MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519`.
- Vault: Argon2id-derived key + ChaCha20-Poly1305; versioned, account- and
  channel-bound history.
- Device approval: Ed25519 signatures from an already-authorized device.
- These are classical asymmetric algorithms and therefore do **not** meet the
  post-quantum first-release gate.

## Dependency blocker

`davey` 0.2.0 (Discord voice E2EE) pins:

- `openmls` 0.8.1 / `openmls_rust_crypto` 0.5.1
- HPKE 0.6 → libcrux-sha3 0.0.6 → exact `hax-lib = 0.3.6`

OpenMLS 0.10.0-rc.2 uses:

- `openmls_rust_crypto` 0.7.0-rc.2
- HPKE 0.7 → libcrux-sha3 0.0.10 → exact `hax-lib = 0.3.7`

Cargo cannot resolve both exact hax-lib pins in one workspace. The resolution
path is a supported `davey` upgrade or isolating voice into a separately built
component. Cryptographic crates are not patched or forked by hand.

## Isolated evaluation workspace

`pq-research/` is a separate Cargo workspace, so its lockfile cannot affect the
main client. It uses:

- `openmls` 0.10.0-rc.2 with `draft-ietf-mls-pq-ciphersuites`
- `openmls_rust_crypto` 0.7.0-rc.2
- `openmls_basic_credential` 0.7.0-rc.2
- `openmls_traits` 0.7.0-rc.2

Command:

```bash
cd pq-research
cargo run --release
```

Measured on the development host (debug-built client not involved; single run,
software-only, not a formal benchmark):

| Metric | Value |
|---|---:|
| Suite | MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519 |
| KeyPackage generation | 0.385 ms |
| Group creation | 0.241 ms |
| Add member + commit | 2.121 ms |
| Join from Welcome | 0.960 ms |
| Encrypt average (5 messages) | 0.072 ms |
| Decrypt average (5 messages) | 0.113 ms |
| KeyPackage size | 2,641 B |
| Commit size | 5,444 B |
| Welcome size | 5,531 B |
| Application ciphertext | 173 B |

These numbers are indicative only: no CPU pinning, repeated warm-up, memory
measurement or cross-machine comparison was performed.

## Suite coverage finding

OpenMLS 0.10.0-rc.2, as inspected, exposes this PQ draft suite:

- `MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519`

It combines ML-KEM-768 with X25519 for key establishment, but authenticates
with **Ed25519**, which is not post-quantum. No ML-DSA-authenticated MLS suite
was present in the inspected release. Therefore:

- The target "ML-KEM-768 + ML-DSA-65 + AES-256-GCM" and
  "ML-KEM-1024 + ML-DSA-87 + AES-256-GCM" suites are **not yet available** in
  this library release.
- The available draft suite is useful for KEM migration, size and performance
  research only.
- It must not be advertised as complete post-quantum MLS or production
  security.

## Migration design (not yet implemented)

1. Version every cryptographic object: vault state, device credential,
   KeyPackage envelope, MLS application envelope and suite identifier.
2. Negotiate suites explicitly; reject unknown or downgraded suites. Never fall
   back to classical text or classical MLS when a PQ suite was expected.
3. Establish fresh PQ identities and groups when migrating; classical group
   secrets cannot be upgraded retroactively. Previously captured classical
   ciphertext remains exposed.
4. Keep Argon2id + authenticated 256-bit symmetric encryption for vaults and
   attachment keys; those are not replaced by PQ KEMs.
5. Migrate voice/DAVE and signed-update trust separately. A post-quantum
   messaging claim does not cover TLS, software signatures or Discord media.
6. Require TLS before any non-loopback deployment; the local host currently
   enforces loopback URLs.

## Open release gates

- Supported, reviewed ML-DSA (or equivalent PQ signature) MLS integration.
- Resolution of the davey/HPKE/hax-lib graph without ad-hoc crypto patches.
- PQ multi-client tests against file storage and PostgreSQL.
- Full benchmarks: key generation, signing, verification, commits, latency,
  payload size, CPU, RAM and Android-relevant constraints.
- Independent cryptographic and protocol review.
- Production TLS, update signing, backup/recovery and deployment approval.
