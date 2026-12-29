# matrix-rtc-livekit, changed

From matrix-rust-rtc 0.6.1 (Element Creations Ltd., AGPL-3.0-only), commit
`c6f371337d652e17afdcd640b3fa6b2135597a29`, crate `crates/matrix-rtc-livekit`.

Changes made for harbour-xmatic (2026-12-29):

- `src/session.rs`: the SFU address from the token answer is put to
  `SFU_ADDRESS_RULE` before the connection is opened; without a rule set, no
  connection is made.
- `src/session.rs` also holds the rule itself; the error `RefusedAddress` is new.
- `Cargo.toml`: stands alone instead of inheriting from the workspace; the
  Android dependency and the development dependencies are gone.
