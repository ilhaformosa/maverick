# Snow 0.10.0 dependency backport

The library sources, build script, README and both licenses are copied
byte for byte from the crates.io `snow-0.10.0.crate` archive. Its SHA-256
is `599b506ccc4aff8cf7844bc42cf783009a434c1e26c964432560fb6d6ad02d82`.
The archive records upstream commit `4bb43f50370bdb3e8b1b57814ac662864db2704f`.

The manifest is based on the archive's `Cargo.toml.orig`. It selects
curve25519-dalek 5.1.0 or later in the 5.x line. The upstream bench target
and development dependencies are omitted from this library-only copy.
Maverick runs its own fixed Noise transcript and feature-enabled handshake
tests. [RustSec advisory](https://rustsec.org/advisories/RUSTSEC-2026-0620.html)
and [upstream dependency update](https://github.com/mcginty/snow/pull/222).

Cargo records Snow as a path dependency. The dependency inventory checks
`upstream-audit.lock` separately so new advisories against the original
Snow release are still reported. The real transitive dependencies are
audited through the workspace lockfile.

Return to a published Snow release when it supports the repaired dependency.
Check the existing transcript, optional Noise tests and release inventories
when removing this directory, its separate audit and the workspace path dependency.
