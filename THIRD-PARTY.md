# Third-party notices

harbour-xmatic itself is AGPL-3.0-or-later (see `LICENSE`). The application
binary links a static Rust library that compiles 649 further crates into
it, and it bundles SQLite. Their terms are listed here because a binary
that carries them has to carry their notices too.

Every crate below is fetched by exact version, recorded in
`core/Cargo.lock`. A crate with a git address in its row comes from that
repository at the commit named there; every other one comes from crates.io
with a checksum, its source at `https://crates.io/crates/<name>/<version>`.
The licence text of each is in the crate's own source tree.

## Weak-copyleft components (MPL-2.0)

These are covered by the Mozilla Public License 2.0. Its section 3.2
requires that anyone receiving this binary is told how to obtain the
source of these files: each is published unmodified at the address
above (crates.io, or the git repository and commit in its row), and no
file of theirs has been changed for this project.

- as_variant 1.3.0 — MPL-2.0
- async-rx 0.2.1 — MPL-2.0
- eyeball 0.8.8 — MPL-2.0
- eyeball-im 0.9.1 — MPL-2.0
- eyeball-im-util 0.11.0 — MPL-2.0
- foghorn-common 0.9.2 — MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261)
- htmlescape 0.3.1 — Apache-2.0 / MIT / MPL-2.0
- imbl 7.0.2 — MPL-2.0+
- imbl-sized-chunks 0.2.0 — MPL-2.0+
- leghorn 0.5.1 — MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261)
- leghorn-build 0.5.0 — MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261)
- readlock 0.1.11 — MPL-2.0
- readlock-tokio 0.1.6 — MPL-2.0

## Bundled SQLite

SQLite is compiled from bundled sources (`libsqlite3-sys`) instead of
linking the device's library. SQLite itself is in the public domain.

## libwebrtc

Calls link the WebRTC library statically. It is built for this project, on
aarch64 and armv7hl, from LiveKit's WebRTC fork
(`https://github.com/webrtc-sdk/webrtc`, branch `m150_release`, commit
`a545de4`, Chromium/WebRTC milestone M150) by the scripts in the `libwebrtc`
directory of `webrtc-sys` 0.3.51 (`https://crates.io/crates/webrtc-sys/0.3.51`),
extended by an `--arch arm` case (ARMv7-A, hard float, NEON) that changes build
flags only; both architectures are built without X11 and PipeWire. The
scripts are carried in `scripts/webrtc/`; nothing prebuilt is linked.

- WebRTC — BSD-3-Clause, with the WebRTC patent grant. It embeds Chromium's
  libc++/libc++abi (Apache-2.0 WITH LLVM-exception), BoringSSL (OpenSSL/ISC),
  libvpx, libaom, dav1d, libyuv, libjpeg-turbo, OpenH264, Opus, abseil, the
  audio processing module that cancels the echo, and others under permissive
  licences, and **FFmpeg under LGPL-2.1** (with H.264 and HEVC decoders). All
  of them are listed with their texts in `licenses/libwebrtc-LICENSE.md`.

Changed for this project: security fixes that landed upstream after the
fork's commit are applied on top, to WebRTC, libvpx and libyuv, as the
patches in `scripts/webrtc/patches/security/` (each names its upstream commit
and reason). The source that is built is therefore the fork's commit plus
LiveKit's own patches from its build scripts plus those patches. harbour-xmatic's own source is complete, so the binary can be
relinked against a modified library by rebuilding it.

## webrtc-sys, vendored

The `webrtc-sys` crate 0.3.51 (LiveKit, Apache-2.0) is carried in
`core/vendor/webrtc-sys` with changes of this project: `build.rs` knows the
armv7hl sysroot and triple, lazy-loads no desktop-capture libraries and is
rebuilt whenever `libwebrtc.a` changes; `src/desktop_capturer.cpp` never
creates a capturer (libwebrtc is built without X11 and PipeWire), and
`include/livekit/desktop_capturer.h` reads a rectangle's corner through the
accessor this libwebrtc has. The crate's `NOTICE.md` ships with the package.

## matrix-rtc-livekit, vendored

The crate `matrix-rtc-livekit` 0.6.1 (Element Creations Ltd., AGPL-3.0-only)
is carried in `core/vendor/matrix-rtc-livekit` with one change of this project:
the call server's address is checked before the connection is opened. Its
`NOTICE.md` names origin, commit and changes.

## Copyleft components (AGPL-3.0)

- matrix-rtc-core, matrix-rtc-call, matrix-rtc-call-sdk, matrix-rtc-livekit,
  matrix-rtc-transport 0.6.1 (Element Creations Ltd.) — AGPL-3.0-only (or a
  commercial licence from Element). Their source is published at the git
  address and commit in the table below; harbour-xmatic is AGPL-3.0-or-later
  and its own source is published, which meets the licence's terms. Because
  these are "only", the combined binary is in effect AGPL-3.0-only.

## All linked crates

| Crate | Version | Licence |
|---|---|---|
| accessory | 2.1.0 | MIT OR Apache-2.0 |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| aead | 0.5.2 | MIT OR Apache-2.0 |
| aead | 0.6.1 | MIT OR Apache-2.0 |
| aes | 0.8.4 | MIT OR Apache-2.0 |
| aes | 0.9.4 | MIT OR Apache-2.0 |
| aes-gcm | 0.10.3 | Apache-2.0 OR MIT |
| aho-corasick | 1.1.4 | Unlicense OR MIT |
| android_system_properties | 0.1.5 | MIT/Apache-2.0 |
| anstyle | 1.0.15 | MIT OR Apache-2.0 |
| anyhow | 1.0.104 | MIT OR Apache-2.0 |
| anymap3 | 1.1.0 | BlueOak-1.0.0 OR MIT OR Apache-2.0 |
| arc-swap | 1.9.2 | MIT OR Apache-2.0 |
| archery | 1.2.2 | MIT |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 |
| as_variant | 1.3.0 | MPL-2.0 |
| assign | 1.1.1 | MIT |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 |
| async-compression | 0.4.42 | MIT OR Apache-2.0 |
| async-recursion | 1.1.1 | MIT OR Apache-2.0 |
| async-rx | 0.2.1 | MPL-2.0 |
| async-stream | 0.3.6 | MIT |
| async-stream-impl | 0.3.6 | MIT |
| async-trait | 0.1.92 | MIT OR Apache-2.0 |
| async_cell | 0.2.3 | MIT |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT |
| autocfg | 1.5.1 | Apache-2.0 OR MIT |
| aws-lc-rs | 1.18.1 | ISC AND (Apache-2.0 OR ISC) |
| aws-lc-sys | 0.45.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) |
| axum | 0.8.9 | MIT |
| axum-core | 0.5.6 | MIT |
| backon | 1.7.1 | Apache-2.0 |
| base16ct | 1.0.0 | Apache-2.0 OR MIT |
| base64 | 0.21.7 | MIT OR Apache-2.0 |
| base64 | 0.22.1 | MIT OR Apache-2.0 |
| base64 | 0.23.1 | MIT OR Apache-2.0 |
| base64ct | 1.8.3 | Apache-2.0 OR MIT |
| bitflags | 2.13.2 | MIT OR Apache-2.0 |
| bitpacking | 0.9.3 | MIT |
| blake3 | 1.8.9 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 |
| block-buffer | 0.12.1 | MIT OR Apache-2.0 |
| block-padding | 0.4.2 | MIT OR Apache-2.0 |
| block2 | 0.6.2 | MIT |
| bmrng | 0.5.2 | MIT OR Apache-2.0 |
| bon | 3.10.0 | MIT OR Apache-2.0 |
| bon-macros | 3.10.0 | MIT OR Apache-2.0 |
| bs58 | 0.5.1 | MIT/Apache-2.0 |
| bumpalo | 3.20.3 | MIT OR Apache-2.0 |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| byteorder | 1.5.1 | Unlicense OR MIT |
| bytes | 1.12.2 | MIT |
| bytesize | 2.7.0 | Apache-2.0 |
| cbc | 0.2.1 | MIT OR Apache-2.0 |
| cc | 1.3.0 | MIT OR Apache-2.0 |
| census | 0.4.2 | MIT |
| cesu8 | 1.1.0 | Apache-2.0/MIT |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 |
| cfg_aliases | 0.2.2 | MIT |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 |
| chacha20poly1305 | 0.11.0 | Apache-2.0 OR MIT |
| chrono | 0.4.45 | MIT OR Apache-2.0 |
| cipher | 0.4.4 | MIT OR Apache-2.0 |
| cipher | 0.5.2 | MIT OR Apache-2.0 |
| clap | 4.6.10 | MIT OR Apache-2.0 |
| clap_builder | 4.6.10 | MIT OR Apache-2.0 |
| clap_lex | 1.1.2 | MIT OR Apache-2.0 |
| cmake | 0.1.58 | MIT OR Apache-2.0 |
| cmov | 0.5.4 | Apache-2.0 OR MIT |
| codespan-reporting | 0.13.1 | Apache-2.0 |
| combine | 4.6.7 | MIT |
| compression-codecs | 0.4.38 | MIT OR Apache-2.0 |
| compression-core | 0.4.32 | MIT OR Apache-2.0 |
| const-oid | 0.10.2 | Apache-2.0 OR MIT |
| const_panic | 0.2.15 | Zlib |
| constant_time_eq | 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 |
| cpubits | 0.1.1 | MIT OR Apache-2.0 |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 |
| cpufeatures | 0.3.0 | MIT OR Apache-2.0 |
| crc32fast | 1.5.0 | MIT OR Apache-2.0 |
| crossbeam-channel | 0.5.16 | MIT OR Apache-2.0 |
| crossbeam-deque | 0.8.7 | MIT OR Apache-2.0 |
| crossbeam-epoch | 0.9.20 | MIT OR Apache-2.0 |
| crossbeam-utils | 0.8.22 | MIT OR Apache-2.0 |
| crunchy | 0.2.4 | MIT |
| crypto-bigint | 0.7.11 | Apache-2.0 OR MIT |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 |
| ctr | 0.10.1 | MIT OR Apache-2.0 |
| ctr | 0.9.2 | MIT OR Apache-2.0 |
| ctutils | 0.4.8 | Apache-2.0 OR MIT |
| curve25519-dalek | 5.1.0 | BSD-3-Clause |
| curve25519-dalek-derive | 0.1.1 | MIT/Apache-2.0 |
| cxx | 1.0.205 | MIT OR Apache-2.0 |
| cxx-build | 1.0.205 | MIT OR Apache-2.0 |
| cxxbridge-cmd | 1.0.205 | MIT OR Apache-2.0 |
| cxxbridge-flags | 1.0.205 | MIT OR Apache-2.0 |
| cxxbridge-macro | 1.0.205 | MIT OR Apache-2.0 |
| darling | 0.14.4 | MIT |
| darling | 0.24.1 | MIT |
| darling_core | 0.14.4 | MIT |
| darling_core | 0.24.1 | MIT |
| darling_macro | 0.14.4 | MIT |
| darling_macro | 0.24.1 | MIT |
| data-encoding | 2.11.1 | MIT |
| datasketches | 0.5.0 | Apache-2.0 |
| date_header | 1.0.5 | MIT/Apache-2.0 |
| deadpool | 0.13.1 | MIT OR Apache-2.0 |
| deadpool-runtime | 0.3.1 | MIT OR Apache-2.0 |
| deadpool-sync | 0.2.0 | MIT OR Apache-2.0 |
| decancer | 4.0.0 | MIT |
| delegate-display | 3.0.0 | MIT |
| der | 0.8.3 | Apache-2.0 OR MIT |
| deranged | 0.5.8 | MIT OR Apache-2.0 |
| derivative | 2.2.0 | MIT/Apache-2.0 |
| derive_more | 1.0.0 | MIT |
| derive_more | 2.1.1 | MIT |
| derive_more-impl | 1.0.0 | MIT |
| derive_more-impl | 2.1.1 | MIT |
| device-info | 0.1.1 | Apache-2.0 |
| digest | 0.10.7 | MIT OR Apache-2.0 |
| digest | 0.11.3 | MIT OR Apache-2.0 |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT |
| displaydoc | 0.2.6 | MIT OR Apache-2.0 |
| downcast-rs | 2.0.2 | MIT OR Apache-2.0 |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| ecdsa | 0.17.0 | Apache-2.0 OR MIT |
| ed25519 | 3.0.0 | Apache-2.0 OR MIT |
| ed25519-dalek | 3.0.0 | BSD-3-Clause |
| either | 1.16.0 | MIT OR Apache-2.0 |
| elliptic-curve | 0.14.3 | Apache-2.0 OR MIT |
| emojis | 0.9.1 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| endi | 1.1.1 | MIT |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 |
| equivalent | 1.0.2 | Apache-2.0 OR MIT |
| erased-serde | 0.4.10 | MIT OR Apache-2.0 |
| errno | 0.3.14 | MIT OR Apache-2.0 |
| event-listener | 5.4.2 | Apache-2.0 OR MIT |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT |
| eyeball | 0.8.8 | MPL-2.0 |
| eyeball-im | 0.9.1 | MPL-2.0 |
| eyeball-im-util | 0.11.0 | MPL-2.0 |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 |
| fancy_constructor | 2.1.0 | MIT OR Apache-2.0 |
| fastdivide | 0.4.2 | zlib-acknowledgement OR MIT |
| fastrand | 2.5.0 | Apache-2.0 OR MIT |
| ff | 0.14.0 | MIT/Apache-2.0 |
| fiat-crypto | 0.3.0 | MIT OR Apache-2.0 OR BSD-1-Clause |
| find-msvc-tools | 0.1.9 | MIT OR Apache-2.0 |
| fixedbitset | 0.5.9 | MIT OR Apache-2.0 |
| flate2 | 1.1.9 | MIT OR Apache-2.0 |
| fnv | 1.0.7 | Apache-2.0 / MIT |
| foghorn-common | 0.9.2 | MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261) |
| foldhash | 0.1.5 | Zlib |
| foldhash | 0.2.0 | Zlib |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 |
| from_variants | 1.0.2 | MIT/Apache-2.0 |
| from_variants_impl | 1.0.2 | MIT/Apache-2.0 |
| frostem | 1.20260821.8 | BSD-3-Clause |
| fs2 | 0.4.3 | MIT/Apache-2.0 |
| fs4 | 0.13.1 | MIT OR Apache-2.0 |
| fs4 | 1.1.1 | MIT OR Apache-2.0 |
| fs_extra | 1.3.0 | MIT |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 |
| futures-core | 0.3.34 | MIT OR Apache-2.0 |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 |
| futures-io | 0.3.34 | MIT OR Apache-2.0 |
| futures-lite | 2.6.1 | Apache-2.0 OR MIT |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 |
| futures-task | 0.3.34 | MIT OR Apache-2.0 |
| futures-util | 0.3.34 | MIT OR Apache-2.0 |
| fuzzy-matcher | 0.3.7 | MIT |
| g2gen | 1.2.2 | MIT/Apache-2.0 |
| g2p | 1.2.2 | MIT/Apache-2.0 |
| g2poly | 1.2.2 | MIT/Apache-2.0 |
| generator | 0.8.9 | MIT/Apache-2.0 |
| generic-array | 0.14.7 | MIT |
| getrandom | 0.2.17 | MIT OR Apache-2.0 |
| getrandom | 0.3.4 | MIT OR Apache-2.0 |
| getrandom | 0.4.4 | MIT OR Apache-2.0 |
| ghash | 0.5.1 | Apache-2.0 OR MIT |
| glob | 0.3.4 | MIT OR Apache-2.0 |
| gloo-timers | 0.3.0 | MIT OR Apache-2.0 |
| gloo-timers | 0.4.1 | MIT OR Apache-2.0 |
| gloo-utils | 0.3.1 | MIT OR Apache-2.0 |
| group | 0.14.0 | MIT/Apache-2.0 |
| growable-bloom-filter | 2.1.1 | MIT |
| h2 | 0.4.19 | MIT |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 |
| hashlink | 0.12.2 | MIT OR Apache-2.0 |
| heck | 0.5.0 | MIT OR Apache-2.0 |
| hermit-abi | 0.5.2 | MIT OR Apache-2.0 |
| hex | 0.4.3 | MIT OR Apache-2.0 |
| hkdf | 0.12.4 | MIT OR Apache-2.0 |
| hkdf | 0.13.0 | MIT OR Apache-2.0 |
| hmac | 0.12.1 | MIT OR Apache-2.0 |
| hmac | 0.13.0 | MIT OR Apache-2.0 |
| hpke | 0.15.3 | MIT/Apache-2.0 |
| html5ever | 0.39.0 | MIT OR Apache-2.0 |
| htmlescape | 0.3.1 | Apache-2.0 / MIT / MPL-2.0 |
| http | 1.6.0 | MIT OR Apache-2.0 |
| http-auth | 0.1.10 | MIT/Apache-2.0 |
| http-body | 1.1.0 | MIT |
| http-body-util | 0.1.4 | MIT |
| httparse | 1.10.1 | MIT OR Apache-2.0 |
| httpdate | 1.0.3 | MIT OR Apache-2.0 |
| hybrid-array | 0.4.14 | MIT OR Apache-2.0 |
| hyper | 1.11.0 | MIT |
| hyper-rustls | 0.27.9 | Apache-2.0 OR ISC OR MIT |
| hyper-util | 0.1.20 | MIT |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 |
| iana-time-zone-haiku | 0.1.2 | MIT OR Apache-2.0 |
| icu_collections | 2.2.0 | Unicode-3.0 |
| icu_locale_core | 2.2.0 | Unicode-3.0 |
| icu_normalizer | 2.2.0 | Unicode-3.0 |
| icu_normalizer_data | 2.2.0 | Unicode-3.0 |
| icu_properties | 2.2.0 | Unicode-3.0 |
| icu_properties_data | 2.2.0 | Unicode-3.0 |
| icu_provider | 2.2.0 | Unicode-3.0 |
| ident_case | 1.0.1 | MIT/Apache-2.0 |
| idna | 1.1.0 | MIT OR Apache-2.0 |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT |
| imbl | 7.0.2 | MPL-2.0+ |
| imbl-sized-chunks | 0.2.0 | MPL-2.0+ |
| impartial-ord | 1.0.6 | MIT |
| indexmap | 2.14.2 | Apache-2.0 OR MIT |
| inout | 0.1.4 | MIT OR Apache-2.0 |
| inout | 0.2.2 | MIT OR Apache-2.0 |
| inventory | 0.3.24 | MIT OR Apache-2.0 |
| ipnet | 2.12.0 | MIT OR Apache-2.0 |
| itertools | 0.14.0 | MIT OR Apache-2.0 |
| itertools | 0.15.0 | MIT OR Apache-2.0 |
| itoa | 1.0.18 | MIT OR Apache-2.0 |
| jiff | 1.1.1 | Unlicense OR MIT |
| jiff-core | 1.1.1 | Unlicense OR MIT |
| jiff-static | 1.1.1 | Unlicense OR MIT |
| jni | 0.21.1 | MIT/Apache-2.0 |
| jni | 0.22.4 | MIT OR Apache-2.0 |
| jni-macros | 0.22.4 | MIT OR Apache-2.0 |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 |
| jobserver | 0.1.35 | MIT OR Apache-2.0 |
| js-sys | 0.3.107 | MIT OR Apache-2.0 |
| js_int | 0.2.2 | MIT |
| js_option | 0.2.0 | MIT |
| konst | 0.4.3 | Zlib |
| language-tags | 0.3.2 | MIT/Apache-2.0 |
| lazy_static | 1.5.0 | MIT OR Apache-2.0 |
| leghorn | 0.5.1 | MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261) |
| leghorn-build | 0.5.0 | MPL-2.0 (git: https://git.agnos.is/projectmoon/foghorn, commit b6e29b2291eac3275f3804c9aaa148939d60a261) |
| levenshtein_automata | 0.2.1 | MIT |
| libc | 0.2.192 | MIT OR Apache-2.0 |
| libloading | 0.8.9 | ISC |
| libpulse-binding | 2.30.1 | MIT OR Apache-2.0 |
| libpulse-sys | 1.23.0 | MIT OR Apache-2.0 |
| libsqlite3-sys | 0.40.0 | MIT |
| libwebrtc | 0.3.54 | Apache-2.0 |
| link-cplusplus | 1.0.12 | MIT OR Apache-2.0 |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| litemap | 0.8.2 | Unicode-3.0 |
| livekit | 0.9.7 | Apache-2.0 |
| livekit-common | 0.1.6 | Apache-2.0 |
| livekit-data-stream | 0.1.9 | Apache-2.0 |
| livekit-datatrack | 0.2.4 | Apache-2.0 |
| livekit-net | 0.1.4 | Apache-2.0 |
| livekit-protocol | 0.8.2 | Apache-2.0 |
| livekit-region | 0.1.1 | Apache-2.0 |
| livekit-rpc | 0.1.5 | Apache-2.0 |
| livekit-signaling | 0.1.7 | Apache-2.0 |
| lock_api | 0.4.14 | MIT OR Apache-2.0 |
| log | 0.4.33 | MIT OR Apache-2.0 |
| loom | 0.7.2 | MIT |
| lru | 0.18.5 | MIT |
| lru | 0.19.3 | MIT |
| lru-slab | 0.1.2 | MIT OR Apache-2.0 OR Zlib |
| lz4_flex | 0.14.2 | MIT |
| macroific | 2.0.0 | Apache-2.0 |
| macroific_attr_parse | 2.0.0 | Apache-2.0 |
| macroific_core | 2.0.0 | Apache-2.0 |
| macroific_macro | 2.0.0 | Apache-2.0 |
| maplit | 1.0.2 | MIT/Apache-2.0 |
| markup5ever | 0.39.0 | MIT OR Apache-2.0 |
| matchers | 0.2.0 | MIT |
| matchit | 0.8.4 | MIT AND BSD-3-Clause |
| matrix-pickle | 0.2.3 | Apache-2.0 |
| matrix-pickle-derive | 0.2.3 | Apache-2.0 |
| matrix-rtc-call | 0.6.1 | AGPL-3.0-only OR LicenseRef-Element-Commercial (git: https://github.com/element-hq/matrix-rust-rtc, commit c6f371337d652e17afdcd640b3fa6b2135597a29) |
| matrix-rtc-call-sdk | 0.6.1 | AGPL-3.0-only OR LicenseRef-Element-Commercial (git: https://github.com/element-hq/matrix-rust-rtc, commit c6f371337d652e17afdcd640b3fa6b2135597a29) |
| matrix-rtc-core | 0.6.1 | AGPL-3.0-only OR LicenseRef-Element-Commercial (git: https://github.com/element-hq/matrix-rust-rtc, commit c6f371337d652e17afdcd640b3fa6b2135597a29) |
| matrix-rtc-livekit | 0.6.1 | AGPL-3.0-only OR LicenseRef-Element-Commercial (vendored with changes: core/vendor/matrix-rtc-livekit) |
| matrix-rtc-transport | 0.6.1 | AGPL-3.0-only OR LicenseRef-Element-Commercial (git: https://github.com/element-hq/matrix-rust-rtc, commit c6f371337d652e17afdcd640b3fa6b2135597a29) |
| matrix-sdk | 0.21.0 | Apache-2.0 |
| matrix-sdk-base | 0.21.0 | Apache-2.0 |
| matrix-sdk-common | 0.21.0 | Apache-2.0 |
| matrix-sdk-crypto | 0.21.0 | Apache-2.0 |
| matrix-sdk-indexeddb | 0.21.0 | Apache-2.0 |
| matrix-sdk-qrcode | 0.21.0 | Apache-2.0 |
| matrix-sdk-search | 0.21.0 | Apache-2.0 |
| matrix-sdk-sqlite | 0.21.0 | Apache-2.0 |
| matrix-sdk-store-encryption | 0.21.0 | Apache-2.0 |
| matrix-sdk-ui | 0.21.0 | Apache-2.0 |
| matrix_indexed_db_futures | 0.7.0 | MIT |
| matrix_indexed_db_futures_macros_internal | 1.0.0 | MIT |
| measure_time | 0.9.0 | MIT |
| memchr | 2.8.3 | Unlicense OR MIT |
| memmap2 | 0.9.11 | MIT OR Apache-2.0 |
| memoffset | 0.9.1 | MIT |
| mime | 0.3.18 | MIT OR Apache-2.0 |
| mime2ext | 0.1.54 | MIT |
| minimal-lexical | 0.2.1 | MIT/Apache-2.0 |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| mio | 1.2.2 | MIT |
| multimap | 0.10.1 | MIT OR Apache-2.0 |
| murmurhash32 | 0.4.0 | MIT |
| new_debug_unreachable | 1.0.6 | MIT |
| nix | 0.31.4 | MIT |
| nom | 7.1.3 | MIT |
| nu-ansi-term | 0.50.3 | MIT |
| num-conv | 0.2.2 | MIT OR Apache-2.0 |
| num-derive | 0.4.2 | MIT OR Apache-2.0 |
| num-traits | 0.2.19 | MIT OR Apache-2.0 |
| num_cpus | 1.17.0 | MIT OR Apache-2.0 |
| oauth2 | 5.0.0 | MIT OR Apache-2.0 |
| oauth2-reqwest | 0.1.0-alpha.3 | MIT |
| objc2 | 0.6.5 | MIT |
| objc2-cloud-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-data | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-image | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-location | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-encode | 4.1.0 | MIT |
| objc2-foundation | 0.3.2 | MIT |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-ui-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| objc2-user-notifications | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| once_cell | 1.21.4 | MIT OR Apache-2.0 |
| oneshot | 0.1.13 | MIT OR Apache-2.0 |
| opaque-debug | 0.3.1 | MIT OR Apache-2.0 |
| openssl-probe | 0.2.1 | MIT OR Apache-2.0 |
| ordered-float | 5.5.0 | MIT |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 |
| os_info | 3.15.0 | MIT |
| ownedbytes | 0.9.0 | MIT |
| p256 | 0.14.0 | Apache-2.0 OR MIT |
| parking | 2.2.1 | Apache-2.0 OR MIT |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 |
| pbjson | 0.9.0 | MIT |
| pbjson-build | 0.9.0 | MIT |
| pbjson-types | 0.9.0 | MIT |
| pbkdf2 | 0.13.0 | MIT OR Apache-2.0 |
| pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 |
| petgraph | 0.8.3 | MIT OR Apache-2.0 |
| phf | 0.13.1 | MIT |
| phf_codegen | 0.13.1 | MIT |
| phf_generator | 0.13.1 | MIT |
| phf_shared | 0.13.1 | MIT |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT |
| pkcs8 | 0.11.0 | Apache-2.0 OR MIT |
| pkg-config | 0.3.33 | MIT OR Apache-2.0 |
| poly1305 | 0.9.1 | Apache-2.0 OR MIT |
| polyval | 0.6.2 | Apache-2.0 OR MIT |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT |
| potential_utf | 0.1.5 | Unicode-3.0 |
| powerfmt | 0.2.0 | MIT OR Apache-2.0 |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 |
| precomputed-hash | 0.1.1 | MIT |
| prettyplease | 0.2.37 | MIT OR Apache-2.0 |
| prettyplease | 0.3.0 | MIT OR Apache-2.0 |
| primefield | 0.14.0 | Apache-2.0 OR MIT |
| primeorder | 0.14.0 | Apache-2.0 OR MIT |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 |
| prost | 0.14.6 | Apache-2.0 |
| prost-build | 0.14.4 | Apache-2.0 |
| prost-derive | 0.14.6 | Apache-2.0 |
| prost-types | 0.14.4 | Apache-2.0 |
| qrcode | 0.14.1 | MIT OR Apache-2.0 |
| qrcode | 0.15.0 | MIT OR Apache-2.0 |
| quinn | 0.11.11 | MIT OR Apache-2.0 |
| quinn-proto | 0.11.19 | MIT OR Apache-2.0 |
| quinn-udp | 0.5.16 | MIT OR Apache-2.0 |
| quote | 1.0.47 | MIT OR Apache-2.0 |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later |
| rand | 0.10.4 | MIT OR Apache-2.0 |
| rand | 0.8.7 | MIT OR Apache-2.0 |
| rand | 0.9.5 | MIT OR Apache-2.0 |
| rand_chacha | 0.3.1 | MIT OR Apache-2.0 |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 |
| rand_core | 0.10.1 | MIT OR Apache-2.0 |
| rand_core | 0.6.4 | MIT OR Apache-2.0 |
| rand_core | 0.9.5 | MIT OR Apache-2.0 |
| rand_pcg | 0.10.2 | MIT OR Apache-2.0 |
| rand_xoshiro | 0.7.0 | MIT OR Apache-2.0 |
| rayon | 1.12.0 | MIT OR Apache-2.0 |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 |
| readlock | 0.1.11 | MPL-2.0 |
| readlock-tokio | 0.1.6 | MPL-2.0 |
| redox_syscall | 0.5.18 | MIT |
| regex | 1.13.2 | MIT OR Apache-2.0 |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 |
| reqwest | 0.12.28 | MIT OR Apache-2.0 |
| reqwest | 0.13.5 | MIT OR Apache-2.0 |
| rfc6979 | 0.6.0 | Apache-2.0 OR MIT |
| ring | 0.17.14 | Apache-2.0 AND ISC |
| rmp | 0.8.15 | MIT |
| rmp-serde | 1.3.1 | MIT |
| rqrr | 0.11.0 | (MIT OR Apache-2.0) AND ISC |
| rtrb | 0.3.6 | MIT OR Apache-2.0 |
| ruma | 0.18.0 | MIT |
| ruma-client-api | 0.26.0 | MIT |
| ruma-common | 0.21.0 | MIT |
| ruma-events | 0.36.0 | MIT |
| ruma-federation-api | 0.17.0 | MIT |
| ruma-html | 0.10.0 | MIT |
| ruma-identifiers-validation | 0.14.1 | MIT |
| ruma-macros | 0.20.3 | MIT |
| ruma-signatures | 0.23.0 | MIT |
| rusqlite | 0.43.0 | MIT |
| rustc-hash | 2.1.3 | Apache-2.0 OR MIT |
| rustc_version | 0.4.1 | MIT OR Apache-2.0 |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| rustls | 0.23.46 | Apache-2.0 OR ISC OR MIT |
| rustls-native-certs | 0.8.4 | Apache-2.0 OR ISC OR MIT |
| rustls-pki-types | 1.15.1 | MIT OR Apache-2.0 |
| rustls-platform-verifier | 0.7.0 | MIT OR Apache-2.0 |
| rustls-platform-verifier-android | 0.1.1 | MIT OR Apache-2.0 |
| rustls-webpki | 0.103.17 | ISC |
| rustversion | 1.0.23 | MIT OR Apache-2.0 |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 |
| safe_arch | 0.7.4 | Zlib OR Apache-2.0 OR MIT |
| same-file | 1.0.6 | Unlicense/MIT |
| schannel | 0.1.29 | MIT |
| scoped-tls | 1.0.1 | MIT/Apache-2.0 |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 |
| scratch | 1.0.9 | MIT OR Apache-2.0 |
| sealed | 0.6.0 | MIT OR Apache-2.0 |
| sec1 | 0.8.1 | Apache-2.0 OR MIT |
| secrecy | 0.10.3 | Apache-2.0 OR MIT |
| security-framework | 3.7.0 | MIT OR Apache-2.0 |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 |
| semver | 1.0.28 | MIT OR Apache-2.0 |
| serde | 1.0.229 | MIT OR Apache-2.0 |
| serde-tuple-vec-map | 1.0.1 | MIT |
| serde-wasm-bindgen | 0.6.5 | MIT |
| serde_bytes | 0.11.19 | MIT OR Apache-2.0 |
| serde_core | 1.0.229 | MIT OR Apache-2.0 |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 |
| serde_html_form | 0.4.2 | MIT |
| serde_json | 1.0.157 | MIT OR Apache-2.0 |
| serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 |
| serde_spanned | 1.1.1 | MIT OR Apache-2.0 |
| serde_urlencoded | 0.7.1 | MIT/Apache-2.0 |
| serdect | 0.4.3 | Apache-2.0 OR MIT |
| sha1 | 0.10.7 | MIT OR Apache-2.0 |
| sha2 | 0.10.9 | MIT OR Apache-2.0 |
| sha2 | 0.11.3 | MIT OR Apache-2.0 |
| sharded-slab | 0.1.7 | MIT |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| signal-hook-registry | 1.4.8 | MIT OR Apache-2.0 |
| signature | 3.0.0 | Apache-2.0 OR MIT |
| simd-adler32 | 0.3.10 | MIT |
| simd_cesu8 | 1.2.0 | Apache-2.0 OR MIT |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 |
| siphasher | 1.0.3 | MIT/Apache-2.0 |
| sketches-ddsketch | 0.4.1 | Apache-2.0 |
| slab | 0.4.12 | MIT |
| smallvec | 1.15.2 | MIT OR Apache-2.0 |
| socket2 | 0.6.5 | MIT OR Apache-2.0 |
| spki | 0.8.1 | Apache-2.0 OR MIT |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 |
| string_cache | 0.9.0 | MIT OR Apache-2.0 |
| string_cache_codegen | 0.6.1 | MIT OR Apache-2.0 |
| strsim | 0.10.0 | MIT |
| strsim | 0.11.1 | MIT |
| subtle | 2.6.1 | BSD-3-Clause |
| syn | 1.0.109 | MIT OR Apache-2.0 |
| syn | 2.0.119 | MIT OR Apache-2.0 |
| syn | 3.0.3 | MIT OR Apache-2.0 |
| sync_wrapper | 1.0.2 | Apache-2.0 |
| synstructure | 0.13.2 | MIT |
| tantivy | 0.27.0 | MIT |
| tantivy-bitpacker | 0.27.0 | MIT |
| tantivy-columnar | 0.27.0 | MIT |
| tantivy-common | 0.27.0 | MIT |
| tantivy-fst | 0.5.0 | Unlicense/MIT |
| tantivy-query-grammar | 0.27.0 | MIT |
| tantivy-sstable | 0.27.0 | MIT |
| tantivy-stacker | 0.27.0 | MIT |
| tantivy-tokenizer-api | 0.7.0 | MIT |
| tempfile | 3.27.0 | MIT OR Apache-2.0 |
| tendril | 0.5.1 | MIT OR Apache-2.0 |
| termcolor | 1.4.1 | Unlicense OR MIT |
| thiserror | 1.0.69 | MIT OR Apache-2.0 |
| thiserror | 2.0.21 | MIT OR Apache-2.0 |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 |
| thread_local | 1.1.10 | MIT OR Apache-2.0 |
| time | 0.3.55 | MIT OR Apache-2.0 |
| time-core | 0.1.9 | MIT OR Apache-2.0 |
| time-macros | 0.2.32 | MIT OR Apache-2.0 |
| tinystr | 0.8.3 | Unicode-3.0 |
| tinyvec | 1.12.0 | Zlib OR Apache-2.0 OR MIT |
| tinyvec_macros | 0.1.1 | MIT OR Apache-2.0 OR Zlib |
| tokio | 1.54.1 | MIT |
| tokio-macros | 2.7.1 | MIT |
| tokio-rustls | 0.26.4 | MIT OR Apache-2.0 |
| tokio-stream | 0.1.19 | MIT |
| tokio-tungstenite | 0.29.0 | MIT |
| tokio-util | 0.7.20 | MIT |
| toml | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_datetime | 1.1.1+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_edit | 0.25.13+spec-1.1.0 | MIT OR Apache-2.0 |
| toml_parser | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 |
| tower | 0.5.3 | MIT |
| tower-http | 0.6.11 | MIT |
| tower-layer | 0.3.3 | MIT |
| tower-service | 0.3.3 | MIT |
| tracing | 0.1.44 | MIT |
| tracing-attributes | 0.1.31 | MIT |
| tracing-core | 0.1.36 | MIT |
| tracing-log | 0.2.0 | MIT |
| tracing-subscriber | 0.3.23 | MIT |
| try-lock | 0.2.5 | MIT |
| tungstenite | 0.29.0 | MIT OR Apache-2.0 |
| typed-path | 0.13.0 | MIT OR Apache-2.0 |
| typeid | 1.0.3 | MIT OR Apache-2.0 |
| typenum | 1.20.1 | MIT OR Apache-2.0 |
| typetag | 0.2.23 | MIT OR Apache-2.0 |
| typetag-impl | 0.2.23 | MIT OR Apache-2.0 |
| typewit | 1.15.2 | Zlib |
| uds_windows | 1.2.1 | MIT |
| ulid | 3.0.0 | MIT |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 |
| unicode-width | 0.2.3 | MIT OR Apache-2.0 |
| unicode-xid | 0.2.6 | MIT OR Apache-2.0 |
| universal-hash | 0.5.1 | MIT OR Apache-2.0 |
| universal-hash | 0.6.1 | MIT OR Apache-2.0 |
| untrusted | 0.9.0 | ISC |
| unwrap-infallible | 1.0.0 | MIT OR Apache-2.0 |
| url | 2.5.9 | MIT OR Apache-2.0 |
| utf8-ranges | 1.0.5 | Unlicense/MIT |
| utf8_iter | 1.0.4 | Apache-2.0 OR MIT |
| uuid | 1.29.3 | Apache-2.0 OR MIT |
| valuable | 0.1.1 | MIT |
| vcpkg | 0.2.15 | MIT/Apache-2.0 |
| version_check | 0.9.5 | MIT/Apache-2.0 |
| vodozemac | 0.12.0 | Apache-2.0 |
| walkdir | 2.5.0 | Unlicense/MIT |
| want | 0.3.1 | MIT |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 |
| wasm-streams | 0.5.0 | MIT OR Apache-2.0 |
| wasm_evt_listener | 0.1.0 | MIT |
| web-sys | 0.3.107 | MIT OR Apache-2.0 |
| web-time | 1.1.0 | MIT OR Apache-2.0 |
| web_atoms | 0.2.5 | MIT OR Apache-2.0 |
| webpki-root-certs | 1.0.10 | CDLA-Permissive-2.0 |
| webpki-roots | 0.26.11 | CDLA-Permissive-2.0 |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 |
| webrtc-sys | 0.3.51 | Apache-2.0 (vendored with changes: core/vendor/webrtc-sys) |
| webrtc-sys-build | 0.3.21 | Apache-2.0 |
| wide | 0.7.33 | Zlib OR Apache-2.0 OR MIT |
| wildmatch | 2.6.1 | MIT |
| winapi | 0.3.9 | MIT/Apache-2.0 |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |
| winapi-util | 0.1.11 | Unlicense OR MIT |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT/Apache-2.0 |
| windows-core | 0.62.2 | MIT OR Apache-2.0 |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 |
| windows-link | 0.101.0 | MIT OR Apache-2.0 |
| windows-link | 0.2.1 | MIT OR Apache-2.0 |
| windows-result | 0.4.1 | MIT OR Apache-2.0 |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 |
| windows-sys | 0.45.0 | MIT OR Apache-2.0 |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 |
| windows-targets | 0.42.2 | MIT OR Apache-2.0 |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.42.2 | MIT OR Apache-2.0 |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 |
| winnow | 1.0.4 | MIT |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |
| wnaf | 0.14.1 | Apache-2.0 OR MIT |
| writeable | 0.6.3 | Unicode-3.0 |
| x25519-dalek | 3.0.0 | BSD-3-Clause |
| xxhash-rust | 0.8.18 | BSL-1.0 |
| yoke | 0.8.3 | Unicode-3.0 |
| yoke-derive | 0.8.2 | Unicode-3.0 |
| zbus | 5.19.2 | MIT |
| zbus_macros | 5.19.2 | MIT |
| zbus_names | 4.3.4 | MIT |
| zcheapstr | 1.1.0 | MIT |
| zerocopy | 0.8.55 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerocopy-derive | 0.8.55 | BSD-2-Clause OR Apache-2.0 OR MIT |
| zerofrom | 0.1.8 | Unicode-3.0 |
| zerofrom-derive | 0.1.7 | Unicode-3.0 |
| zeroize | 1.9.2 | Apache-2.0 OR MIT |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT |
| zerotrie | 0.2.4 | Unicode-3.0 |
| zerovec | 0.11.6 | Unicode-3.0 |
| zerovec-derive | 0.11.3 | Unicode-3.0 |
| zip | 9.9.0 | MIT |
| zlib-rs | 0.6.9 | Zlib |
| zmij | 1.0.23 | MIT |
| zstd | 0.14.5 | BSD-3-Clause |
| zstd-safe | 8.4.0 | BSD-3-Clause |
| zstd-sys | 2.2.0+zstd.1.6.0 | BSD-3-Clause AND BSD-2-Clause |
| zvariant | 5.15.2 | MIT |
| zvariant_derive | 5.15.0 | MIT |
| zvariant_utils | 4.2.1 | MIT |

Generated from `core/Cargo.lock` and the crates' own `Cargo.toml`
licence fields (`tools/third-party.py`). Regenerate it whenever a
dependency is added or a version changes.
