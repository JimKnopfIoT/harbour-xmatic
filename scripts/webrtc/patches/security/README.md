# Security fixes on top of the fork

The fork's commit `a545de4` branched from WebRTC's M150 before these fixes
landed. Each file is one upstream commit, applied in the order of its number;
the file's first lines name the commit and the reason. Tests are not built;
test changes some patches carry stay unused.

The upstream commits name bug ids, not CVEs; the CVE numbers below come from
the project matching Chrome's advisories to those commits. For libvpx
`572f663c8934` the CVE assignment is the project's own.

| # | Upstream | Reason |
|---|---|---|
| 01 | WebRTC fork `2a0b277` | E2EE: out-of-bounds read on short encrypted frames |
| 02, 03 | WebRTC `bf6f744`, `5ecea90` | CVE-2026-79027, H.264 frame assembly |
| 04 | WebRTC `05e02da` | CVE-2026-118328, FEC |
| 05 | WebRTC `c6c0780` | RTP packetizer hardening (M150 merge) |
| 06 | WebRTC `799b632` | VP9 buffer pool size limit; prerequisite of 13 |
| 07 | WebRTC `190a760` | CVE-2026-78891, packetizer frame size |
| 08 | WebRTC `3987dfb` | corrupted VP8 frames rejected |
| 09 | WebRTC `f7126d6` | CVE-2026-131086, conversion return values |
| 10 | WebRTC `f30a911` | CVE-2026-130958, 10-bit buffer pool |
| 11 | WebRTC `326fd06` | CVE-2026-130921, SRTP with RTCP mux |
| 12 | WebRTC `e47a101` | TURN/STUN socket close |
| 13 | WebRTC `3cdeaaa` | CVE-2026-131086, decoded frame size; ported by hand |
| 14 | libvpx `572f663c8934` | CVE-2026-17759, VP8 decoder |
| 15 | libyuv `8aeb3a9ca363` | row width in a 16-to-8-bit conversion |
