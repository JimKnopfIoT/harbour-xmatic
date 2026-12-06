# libwebrtc for the calls

LiveKit's build scripts for its WebRTC fork, taken from `webrtc-sys` 0.3.51
(Apache-2.0, `libwebrtc/`), with these changes of this project:

- `.gclient` pins the fork's commit `a545de4` instead of the branch head, and
  `build_linux.sh` refuses an existing `src/` that is not at that commit;
- depot_tools is checked out at a pinned commit and runs with
  `DEPOT_TOOLS_UPDATE=0`, so it does not update itself during the build;
- `build_linux.sh` knows `--arch arm` (ARMv7-A, hard float, NEON) for armv7hl;
- both architectures build without X11 and PipeWire, so libwebrtc has no
  desktop capture;
- the output directory is emptied before each build, and a missing
  `desktop_capture.ninja` is written empty;
- `patches/security/` carries fixes that landed upstream after the fork's
  commit, applied after LiveKit's patches (list and reasons in its README).

Build in a directory of its own (about 20 GB), once per architecture:

```sh
cp -r scripts/webrtc/. <dir>/ && cd <dir>
./build_linux.sh --arch arm64 --profile release   # linux-arm64-release/
./build_linux.sh --arch arm --profile release     # linux-arm-release/
```

Then pass the result to `scripts/build-core.sh` as `XM_WEBRTC_DIR`.
