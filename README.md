# xmatic

A native [Matrix](https://matrix.org) client for **Sailfish OS**, with a Silica
interface and a protocol core built on
[matrix-rust-sdk](https://github.com/matrix-org/matrix-rust-sdk).

Sailfish OS 5 still ships Qt 5.6, which rules out the existing Qt Matrix
libraries. xmatic links the same Rust core that modern clients use and keeps Qt
as the view layer, so sliding sync, end-to-end encryption, cross-signing,
device verification and key backup come from upstream rather than from this
repository.

## What works

* Sign-in through the homeserver's own page (OAuth 2.0 / MAS), by device code
  on another machine, or by password where the server offers no OAuth; the
  session survives restarts
* Linking a device by QR code (MSC4108): a new device signs in by showing or
  scanning a code with one that is already signed in, and the signed-in one
  hands over the cross-signing and key-backup keys, so the new one starts
  verified. Both directions, from the login page ("Link with a signed-in
  device") and from the device list ("Link a new device"). It needs an OAuth
  (MAS) account on a homeserver that offers it. Letting a new device in ends
  on the account server's own page in the system browser; on Sailfish 4.6,
  whose browser cannot show that page, xmatic shows its address to open on
  another device. Only scan a code shown by a device in your own hands
* Session and local stores encrypted with a key from Sailfish Secrets. A
  device whose system does not provide that key service creates no store at
  all: it says what is missing, how to install it and how to check the result.
  There is no way past it — the offer to continue unencrypted was withdrawn in
  0.28.1, because the image it was built for is the one the package now refuses
  to install on, and what the button was left doing was letting a dismissed
  system dialog downgrade a device that can encrypt
* Four coloured lines say how safe the device is — backup, recovery,
  cross-signing, local storage. Green is in order, orange is a fault you can
  clear, red is missing. Where something is not green they come up once after
  starting, with the action that fits and "later" always available
* Room list over Simplified Sliding Sync: search, unread counts, favourites,
  low priority, mute
* Timeline in encrypted rooms: send, reply, edit, delete, paginate. A message
  that could not be sent can be sent again or discarded
* Reactions, sent and shown, grouped by character with a count; the picker's
  first tab is yours to fill - press and hold any emoji to keep it there - and
  the keyboard covers what the set does not
* Formatted messages rendered as formatting — bold, italic, struck through,
  underlined, code, quotes, lists, headings, links. The HTML a message carries
  is rewritten inside the app instead of being handed to a markup parser, and
  what the platform's text renderer cannot draw is drawn another way rather
  than dropped
* Formatting on the way out too: hold a word in the message field to mark it,
  then bold, italic, struck through, underlined or monospace from the row that
  appears. Markers typed by hand do the same, and a message without any ships
  no second copy of itself
* Attachments: pictures with full-screen zoom, video, files; save, share,
  forward. Voice messages recorded and played in place - held to record, or
  hands-free with a tap that sends on a second tap or after seven seconds of
  silence - and converted to text on request by an offline speech-to-text
  program from OpenRepos, installed separately
* One picker for an attachment with two tabs: the gallery, divided by the
  folders that exist, and the file system from the home folder down. Both
  select several files at once, into one list
* Pictures are made smaller before they go out and lose their metadata with it,
  the place a photograph was taken included; one that cannot be made smaller
  and carries metadata is not sent unasked. Animations and drawings (GIF, SVG)
  go as they are, and the send page says so. A screenshot keeps every pixel it
  has. A switch on the send page keeps a single picture as it lies
* A switch for the return key: it sends, or it breaks the line. Where it sends,
  holding the send arrow breaks the line instead, and the keyboard stays up
* Device verification in both directions, cross-signing, key backup and
  recovery, and a warning before sending to devices you never verified
* Notifications for rooms not on screen, with a background wake-up; tapping one
  opens the room it is about. Messages written offline go out when the network
  returns
* Rooms: create (public or invite-only, encrypted or not, both settled at
  creation), invite (in an encrypted room with the keys to the earlier messages,
  where the room shows them to new members), join by address, leave, direct
  chats, and a search across public room directories
* Polls, drawn as themselves: the question, a bar under every answer, the own
  choice ticked. Tap to vote, tap again to take it back; create one from the
  room's pull-down, with several answers allowed or the results kept closed
  until the end. Only the poll's creator can end it — the app checks that
  itself, since the protocol library does not — and a closed poll's numbers
  never reach the screen until it ends
* Link previews, off by default: your homeserver fetches the page and the
  message shows its host, title and description underneath. The setting says
  what the server learns from that, and can limit previews to unencrypted
  rooms
* A room opens where you stopped reading, counts as read while it is read, and
  can be marked read from the chat list without opening it
* Matrix links lead into the app: a permalink or a plain #room:server opens the
  room, or offers to join it - the tap itself never joins
* Spaces as their own navigation level: nested, unread badges, rooms added and
  moved by long-press, either list as the start page
* Members: list per room, profile with the encryption identity, moderation
  where the power levels allow it, account-wide ignore list
* Commands in the message line: `/me`, `/invite` with an optional message and
  `/join`; an invitation shows the sender's address and the rooms you share
* Threads: answer in one, or start one from any message; replies stay in the
  room's timeline as well
* Pinned messages, own display name and avatar, profile pictures
* Whether a room is encrypted is a padlock in front of its name: closed, or
  open with its body struck through
* Text typed and not sent stays in the room until it is, per room and per
  thread; it survives a restart in the encrypted local store, and where the
  store is not encrypted it is kept in memory only
* Who read a message, and who set a reaction — both asked for on demand rather
  than carried by every row
* Deleting a message takes a countdown, the way leaving a room does
* A share target for the system's share dialog, running or not
* Voice and video calls in direct chats over **MatrixRTC**, the way Element X
  calls today: native, no web view. In an encrypted chat every audio and video
  frame is end-to-end encrypted, with keys that go only to devices their owner
  has cross-signed; in an unencrypted chat the call is not, and the call page
  says so before anything else. The media go through your homeserver's call
  server, never directly between the phones. Start a call, tap the
  camera within two seconds and it rings as a video call; switch the camera on
  and off at any time, long-press it to pick the front, wide or main lens. The
  loudspeaker and the camera go together: at the ear the camera goes off.
  On aarch64 and on armv7hl (Sailfish OS 4.6) alike, with a WebRTC library
  built here for both; see "Calls and your homeserver" below
* Classic Matrix calls (`m.call`) as well, for contacts whose app does not
  speak MatrixRTC and for homeservers without a call server. **Off by
  default**; switch them on in the chat list's pull-down under Account →
  Privacy → "Classic calls". On, xmatic calls natively where it can and the
  classic way otherwise, incoming classic calls ring, and a room's pull-down
  offers "Classic call" to call that way directly - a native ring never reaches
  an app that only speaks `m.call`, and xmatic cannot tell beforehand. Off, a
  classic call does not ring here and is not answered (the room still shows it
  as a call line), and "Call" is offered in direct chats only
* Thirty-two interface languages, picked in the app rather than only by the
  phone's setting

## What it looks like

| | | |
|---|---|---|
| <img src="screenshots/01-security-status.jpg" alt="Security at a glance" width="240"> | <img src="screenshots/02-verification.jpg" alt="Verification" width="240"> | <img src="screenshots/03-encryption.jpg" alt="Encryption" width="240"> |
| What is not in order yet, and what to do about it | Seven emoji, in the same order on both devices | Backup, recovery, cross-signing, local storage |
| <img src="screenshots/04-account.jpg" alt="The account" width="240"> | <img src="screenshots/05_1-appearance-colours.jpg" alt="Colours" width="240"> | <img src="screenshots/05_2-appearance-options.jpg" alt="More appearance" width="240"> |
| The account, the device and this app | Every bubble, name and text colour is yours to set | Opacity, reactions as pictures |
| <img src="screenshots/06-privacy.jpg" alt="Privacy" width="240"> | <img src="screenshots/07-privacy-device.jpg" alt="On this device" width="240"> | <img src="screenshots/08-languages.jpg" alt="Languages" width="240"> |
| Who may call, and what others learn | What stays here, and for how long | Thirty-two languages, switchable in the app |
| <img src="screenshots/09-rooms.jpg" alt="The room list" width="240"> | <img src="screenshots/10-conversation.jpg" alt="A conversation" width="240"> | <img src="screenshots/11-room-menu.jpg" alt="The room's menu" width="240"> |
| The room list, with search | Replies, reactions, a pinned message and a picture | What a room offers, including a call |
| <img src="screenshots/12-room-info.jpg" alt="Room info" width="240"> | <img src="screenshots/13-rooms-menu.jpg" alt="Starting something" width="240"> | <img src="screenshots/14-directory.jpg" alt="The room directory" width="240"> |
| A room's own settings and address | New chat, new room, join, discover | Public rooms, from your server or another |

Taken on a phone with a camera cutout, across several ambiences — the app takes
its colours from the one you use.

## What does not

* **Homeservers that sign in through their own web page (SSO).** OAuth 2.0 /
  MAS, the device code and the password flow work; the SSO redirect does not,
  and the login page says so.
* **Group calls.** Native calls work in direct chats; a call in a room with
  more people is the next step.
* **The WebRTC library is an M150 build with a selection of fixes carried on
  top.** It is built here from LiveKit's WebRTC fork (`m150_release`, commit
  `a545de4`). The upstream fixes for those CVEs of Chrome M151–M158 that the
  project's own reading places in libwebrtc itself and in its VP8 decoder are
  applied as patches (`scripts/webrtc/patches/security/`); that reading is not
  the vendor's, and the set is a selection: some later commits are
  deliberately not carried (`docs/SECURITY.md` names them). By the same
  reading, most CVEs filed as "WebRTC" lie in the browser around it and do not
  concern this build. A fix that lands upstream later is in this build only
  once it is carried the same way.
* **Video calls on armv7hl are noticeably slower** than on aarch64 (64-bit CPU,
  32-bit userland on the Gemini): they work, but the picture lags.
* The app has to stay open; its cover on the home screen is the running
  process. There is no background daemon, the same way other messengers on
  this platform work.

  Push notifications are the one way around that, and they are **off by
  default, have their own setting, and do nothing until switched on by hand**.
  The feature exists because users asked for it. It needs a UnifiedPush
  distributor installed separately (Foghorn, best with ntfy) and a Matrix
  gateway (ntfy has one), and
  it discloses metadata — which rooms, at what times, how much is unread — to the push server and
  the Matrix gateway, parties that otherwise know nothing about you. Read
  [docs/PUSH.md](docs/PUSH.md) before turning it on. Leaving it off changes
  nothing: no address is created and your homeserver is told nothing.
* Spoilers are marked rather than hidden: the text renderer available here
  cannot hide a run of text.
* **A thread has no locations, polls or voice messages of its own.** Everything
  else works there as in the room; those three are for the room itself.
* **A space badge counts its own rooms.** Unread messages in a sub-space are
  not rolled up into the parent: a space whose traffic is all one level down
  shows how many sub-spaces carry something, not how many messages wait.
* **Most translations are unreviewed.** German is the project language,
  Norwegian came largely from a Norwegian speaker, and Finnish, Swedish and
  Danish had a correction pass. The rest, Chinese and Hindi among them, are a
  single machine pass. An offer to review one is welcome — open an issue and
  you get a numbered sheet.
* Reactions are drawn as the characters they are, which on this Qt means
  monochrome. Pictures of your own can be used instead (Appearance); none are
  shipped and none are downloaded.
* A reaction that is a picture (custom emoji) is shown as a symbol. **By
  default nothing is downloaded for it.** Only where you switch on "Picture
  reactions" under Privacy, and only when you tap such a reaction, is that one
  picture fetched - through your own homeserver, at most 256 KB, as a small
  thumbnail. Each picture is a request to the server it came from.

## Requirements

* Sailfish OS 5.0 or newer on aarch64, or Sailfish OS 4.6 on armv7hl
  (community ports — see the note below), developer mode enabled
* Sailfish OS Platform SDK with the `SailfishOS-5.0.0.62-aarch64` target (and
  `SailfishOS-4.6.0.13-armv7hl` for 32-bit), plus `gstreamer1.0-devel`
  installed into it
* Rust via rustup (version pinned in `rust-toolchain.toml`) and `cbindgen`
* A homeserver supporting Simplified Sliding Sync (MSC4186) — Synapse 1.114 or
  newer
* clang 21 or newer on the host, for the WebRTC part of the calls
* cmake, meson, ninja, pkg-config and curl on the host, for
  `scripts/build-aec.sh` (the echo canceller of classic calls)
* The WebRTC library itself, built once per architecture with Chromium's
  toolchain by `scripts/webrtc/build_linux.sh`, LiveKit's script with this
  project's changes (about 20 GB of checkout; see
  "Building")

### Calls and your homeserver

Native calls (MatrixRTC) need a **call server** at your homeserver: a LiveKit
SFU plus its token service, announced in `/.well-known/matrix/client` as
`org.matrix.msc4143.rtc_foci` or through `/_matrix/client/v1/rtc/transports`.
Without one there are no native calls: xmatic says so on the call page, or
calls the classic way where "Classic calls" is switched on under Privacy.

* **Big public servers** such as matrix.org already have one; nothing to do.
* **Your own server with matrix-docker-ansible-deploy:** set
  `matrix_rtc_enabled: true` in `vars.yml` and run `just install-all`. That
  brings LiveKit, the token service and Synapse's delayed events (MSC4140).
* **Open these ports** in the server's firewall, or the media never connects
  (the call then hangs at "connecting"):

  | Port | Protocol | Used for |
  |---|---|---|
  | 7881 | TCP | ICE over TCP |
  | 7882 | UDP | ICE (UDP mux) |
  | 3479 | UDP | TURN |
  | 5350 | TCP | TURN over TCP |
  | 30000–30020 | UDP | TURN relay range |

* **Recommended:** delayed events (MSC4140). Without them a call still works,
  but if the app is killed mid-call the room shows the call as running until
  the membership expires. matrix.org has them switched off.

### Rooms missing from the list

Symptom: xmatic shows only some of your rooms — typically your chats bridged
from other networks are missing — while other clients show all of them with
the same account.

Cause: the server does not support sliding sync completely. Some hosted
services keep bridged rooms on a separate backend that their sliding sync does
not deliver, although the server advertises
`org.matrix.simplified_msc3575`. The room list of matrix-rust-sdk is built on
sliding sync; the SDK has no `/sync` v2 path for it, so xmatic cannot show
those rooms. Clients that use the classic `/sync` are no comparison; clients
built on sliding sync show the same gap. xmatic compares both counts itself
and says so above the room list.

To check a server, compare the rooms you are in with the count its sliding
sync reports (replace `<server>` and `<token>`, never post the token):

```sh
curl -s -H "Authorization: Bearer <token>" \
  https://<server>/_matrix/client/v3/joined_rooms | jq '.joined_rooms | length'

curl -s -X POST -H "Authorization: Bearer <token>" -H "Content-Type: application/json" \
  "https://<server>/_matrix/client/unstable/org.matrix.simplified_msc3575/sync?timeout=0" \
  -d '{"lists":{"all":{"ranges":[[0,999]],"timeline_limit":0,"required_state":[]}}}' \
  | jq '.lists.all.count'
```

If the second number is clearly lower (for example 318 and 14), the server
does not support sliding sync completely, and xmatic cannot show the missing
rooms.

## Building

```sh
cargo install cbindgen                     # once
XM_WEBRTC_DIR=<webrtc>/linux-arm64-release scripts/build-core.sh   # the Rust core
scripts/build-aec.sh                       # classic-call echo canceller, once per arch
scripts/check.sh                           # tests; a release version does not build without
mb2 -t SailfishOS-5.0.0.62-aarch64 build   # build the RPM
```

32-bit, against Sailfish 4.6 with the matching SDK target:

```sh
SFOS_RELEASE=4.6.0.13 SFOS_ARCH=armv7hl \
    XM_WEBRTC_DIR=<webrtc>/linux-arm-release scripts/build-core.sh
SFOS_RELEASE=4.6.0.13 SFOS_ARCH=armv7hl scripts/build-aec.sh
mb2 -t SailfishOS-4.6.0.13-armv7hl build
```

`<webrtc>` is a build of LiveKit's WebRTC fork made with `scripts/webrtc/`:
LiveKit's own scripts with our changes (commit pinned, `--arch arm` for ARMv7-A
with hard float and NEON, no X11 or PipeWire); see its README. Both
architectures need it: LiveKit's prebuilt library carries desktop capture and
no longer fits.

The package lands in `RPMS/`; install it with `pkcon install-local`. If the SDK
lives somewhere other than `$HOME/SailfishOS-Platform-SDK`, set
`SAILFISH_SDK_ROOT` (and optionally `SFOS_RELEASE` / `SFOS_ARCH`) first.

### Note for ported devices

Some hand-built port images leave the phone user out of the `privileged`
group. Sailfish's sandbox then cannot finish its setup and *any* sandboxed app
silently never starts. Official images are unaffected, and xmatic itself asks
for no privileged permissions. Check before installing:

```sh
id | grep -o privileged
```

If that prints nothing: `devel-su usermod -a -G privileged $USER`, then reboot.

The browser on Sailfish 4.6 cannot render current Matrix sign-in pages. Use
**"Sign in on another device"** instead: the app shows an address and a code,
and the sign-in happens in any other browser.

## How it fits together

```
qml/    Silica UI (Qt 5.6)
src/    C++ bridge: MatrixBridge (QObject), list models, image provider
core/   Rust staticlib "xmatic-core": tokio runtime, matrix-sdk,
        matrix-sdk-ui (SyncService / RoomList / Timeline), bundled SQLite, rustls
```

Commands go into the core as JSON; events come back as JSON through one
callback. That callback fires on a tokio thread, so the C++ side only hops into
the Qt loop with a queued `QMetaObject::invokeMethod`. The SDK's `VectorDiff`
streams map one-to-one onto `QAbstractListModel` insert/remove/change signals —
that mapping is the whole reason for this design. The FFI surface is eight C
functions: six carry JSON messages, two carry the raw video frames of native
MatrixRTC calls; everything else is a JSON message type.

## Licence

Copyright 2026 JimKnopfIoT. GNU Affero General Public License v3.0 or later
(`AGPL-3.0-or-later`), from 0.49.0 on. Releases up to and including 0.48.3
were published under Apache-2.0 and remain available under it; that includes
the contributions merged up to then. The Rust core links a number of upstream
crates, each under its own licence - mostly permissive, a few weak copyleft
(MPL-2.0), and the MatrixRTC library under AGPL-3.0-only. It also links
libwebrtc, built from LiveKit's WebRTC fork, whose parts are permissive except
FFmpeg (LGPL-2.1). Because matrix-rtc is AGPL-3.0-*only*, the combined binary
is in effect AGPL-3.0-only. `THIRD-PARTY.md` lists every component and where
the source of each, the libwebrtc build included, is published.

LLM assisted development
