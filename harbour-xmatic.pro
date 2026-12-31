# xmatic — Sailfish OS qmake project.
#
# The Matrix protocol core is a Rust static library that is cross-built OUTSIDE
# this build, on the host, by scripts/build-core.sh. qmake only links it. Run
# that script once before the first build and again after touching core/.

TARGET = harbour-xmatic

CONFIG += sailfishapp sailfishapp_i18n c++11

QT += network dbus multimedia concurrent positioning

# The media half of a call: Matrix carries only the signalling.
#
# pkg-config is queried directly rather than through link_pkgconfig: enabling
# that feature here resolves PKGCONFIG before sailfishapp.prf has added its own
# entry, which silently drops -lsailfishapp from the link line.
GST_MODULES = gstreamer-1.0 gstreamer-sdp-1.0 gstreamer-webrtc-1.0 gstreamer-video-1.0 nice
QMAKE_CXXFLAGS += $$system(pkg-config --cflags $$GST_MODULES)
QMAKE_CXXFLAGS += $$system(pkg-config --cflags libpulse)

# The store key lives in Sailfish Secrets; same direct pkg-config route as
# GStreamer, for the same sailfishapp.prf reason.
QMAKE_CXXFLAGS += $$system(pkg-config --cflags sailfishsecrets)

# Keep the build machine out of the binary: __FILE__ and Qt's assertions would
# otherwise embed the absolute source path of whoever compiled it.
QMAKE_CXXFLAGS += -ffile-prefix-map=$$PWD=/build

# Binary hardening. FORTIFY needs optimisation, which the release build has.
# stack-protector-strong guards return addresses; full RELRO plus BIND_NOW
# makes the GOT read-only after load; the binary is already position
# independent. These raise the cost of exploiting a decoder bug in a received
# image or video, which is the app's main untrusted-input surface.
QMAKE_CXXFLAGS += -D_FORTIFY_SOURCE=2 -fstack-protector-strong
QMAKE_LFLAGS += -Wl,-z,relro -Wl,-z,now
LIBS += $$system(pkg-config --libs $$GST_MODULES)
LIBS += $$system(pkg-config --libs libpulse)
LIBS += $$system(pkg-config --libs sailfishsecrets)

SOURCES += \
    src/harbour-xmatic.cpp \
    src/appearancesettings.cpp \
    src/appservice.cpp \
    src/behavioursettings.cpp \
    src/appsettings.cpp \
    src/instancelock.cpp \
    src/pushwake.cpp \
    src/pushactions.cpp \
    src/pushbanners.cpp \
    src/languagesettings.cpp \
    src/difflistmodel.cpp \
    src/emojiset.cpp \
    src/emojistore.cpp \
    src/emojiimageprovider.cpp \
    src/outgoingimage.cpp \
    src/videostill.cpp \
    src/imagefacts.cpp \
    src/matrixbridge.cpp \
    src/pollactions.cpp \
    src/sendqueueactions.cpp \
    src/locationactions.cpp \
    src/camerashots.cpp \
    src/readingpositions.cpp \
    src/roomsettings.cpp \
    src/banlist.cpp \
    src/leftrooms.cpp \
    src/pushrules.cpp \
    src/crosssigning.cpp \
    src/roomkeyactions.cpp \
    src/deviceactions.cpp \
    src/draftstore.cpp \
    src/roomadminactions.cpp \
    src/reportactions.cpp \
    src/joinactions.cpp \
    src/invitations.cpp \
    src/inviteblock.cpp \
    src/serverblock.cpp \
    src/identityresetactions.cpp \
    src/secretpayload.cpp \
    src/spacemarkers.cpp \
    src/linkpreviews.cpp \
    src/mentions.cpp \
    src/voicedecode.cpp \
    src/voicetranscripts.cpp \
    src/roomlistmodel.cpp \
    src/roomsortmodel.cpp \
    src/directorymodel.cpp \
    src/membermodel.cpp \
    src/searchmodel.cpp \
    src/timelinemodel.cpp \
    src/callengine.cpp \
    src/nativecall.cpp \
    src/qrlink.cpp \
    src/camerasource.cpp \
    src/callaudiorouter.cpp \
    src/videostream.cpp \
    src/voicerecorder.cpp \
    src/secretskeeper.cpp

HEADERS += \
    src/appearancesettings.h \
    src/appservice.h \
    src/behavioursettings.h \
    src/appsettings.h \
    src/difflistmodel.h \
    src/emojiset.h \
    src/emojistore.h \
    src/emojiimageprovider.h \
    src/instancelock.h \
    src/pushwake.h \
    src/pushactions.h \
    src/pushbanners.h \
    src/languagesettings.h \
    src/matrixbridge.h \
    src/pollactions.h \
    src/sendqueueactions.h \
    src/locationactions.h \
    src/camerashots.h \
    src/readingpositions.h \
    src/roomsettings.h \
    src/banlist.h \
    src/leftrooms.h \
    src/pushrules.h \
    src/crosssigning.h \
    src/roomkeyactions.h \
    src/deviceactions.h \
    src/draftstore.h \
    src/roomadminactions.h \
    src/reportactions.h \
    src/joinactions.h \
    src/invitations.h \
    src/inviteblock.h \
    src/serverblock.h \
    src/identityresetactions.h \
    src/secretpayload.h \
    src/spacemarkers.h \
    src/linkpreviews.h \
    src/mentions.h \
    src/voicedecode.h \
    src/voicetranscripts.h \
    src/outgoingimage.h \
    src/videostill.h \
    src/imagefacts.h \
    src/fileprobe.h \
    src/secretskeeper.h \
    src/roomlistmodel.h \
    src/roomsortmodel.h \
    src/directorymodel.h \
    src/membermodel.h \
    src/searchmodel.h \
    src/timelinemodel.h \
    src/callengine.h \
    src/qrlink.h \
    src/qmlnonetwork.h \
    src/camerasource.h \
    src/callaudiorouter.h \
    src/echocanceller.h \
    src/videostream.h \
    src/voicerecorder.h

# cbindgen writes the C ABI header here (generated, not tracked).
INCLUDEPATH += src/generated

# The package version reaches the build as DEFINES+=XMATIC_VERSION=... from
# the spec. Baked in as a bare command-line define it survives inside a stale
# object file — make only compares file times, so a rebuild where only the
# version changed shipped an About page naming the previous release. Routed
# through a generated header instead, every qmake run touches a file the
# compiler depends on, and the string can never outlive the build that set it.
XMATIC_VERSION_VALUE = dev
for(def, DEFINES) {
    contains(def, "XMATIC_VERSION=.*") {
        XMATIC_VERSION_VALUE = $$replace(def, "XMATIC_VERSION=", "")
    }
}
VERSION_HEADER_LINES = \
    "// Generated by qmake — do not edit." \
    "$${LITERAL_HASH}define XMATIC_VERSION_STRING \"$$XMATIC_VERSION_VALUE\""
!write_file($$PWD/src/generated/xmatic_version.h, VERSION_HEADER_LINES) {
    error("could not write src/generated/xmatic_version.h")
}

# --- Rust core --------------------------------------------------------------
# One Rust triple per RPM architecture; QT_ARCH names the target the qmake
# in the build chroot was built for.
equals(QT_ARCH, arm64): RUST_TARGET = aarch64-unknown-linux-gnu
else:equals(QT_ARCH, arm): RUST_TARGET = armv7-unknown-linux-gnueabihf
else:equals(QT_ARCH, i386): RUST_TARGET = i586-unknown-linux-gnu
else: error("Unsupported QT_ARCH: $$QT_ARCH")
CORE_LIB = $$PWD/core/target/$$RUST_TARGET/release/libxmatic_core.a

!exists($$CORE_LIB) {
    error("Rust core not built: $$CORE_LIB is missing. Run scripts/build-core.sh first.")
}

# The core reports its version via xm_version(), and a stale library once
# shipped trailing the package by two releases. build-core.sh stamps the
# version it built next to the archive; anything else is refused here, so
# bumping the spec without rebuilding the core stops the build instead of
# silently linking old code.
CORE_STAMP = $${CORE_LIB}.version
!exists($$CORE_STAMP) {
    error("No version stamp next to the Rust core ($$CORE_STAMP). Re-run scripts/build-core.sh.")
}
CORE_VERSION = $$cat($$CORE_STAMP)
SPEC_VERSION = $$system(grep ^Version: $$PWD/rpm/harbour-xmatic.spec)
SPEC_VERSION = $$last(SPEC_VERSION)
!equals(CORE_VERSION, $$SPEC_VERSION) {
    error("Rust core is $${CORE_VERSION} but rpm/harbour-xmatic.spec says $${SPEC_VERSION}. Re-run scripts/build-core.sh.")
}
# Same version, older sources: a core built before the last change to core/.
CORE_SOURCE = $$cat($${CORE_LIB}.source)
TREE_SOURCE = $$system(cd $$PWD/core && find src vendor Cargo.toml Cargo.lock -type f | LC_ALL=C sort | xargs sha256sum | sha256sum | cut -c1-16)
!equals(CORE_SOURCE, $$TREE_SOURCE) {
    error("The Rust core was built from other sources than core/ holds now. Re-run scripts/build-core.sh.")
}

# A release (no "+" in its version) needs scripts/check.sh green on these sources.
CHECK_STAMP = $$PWD/core/target/check.stamp
CHECK_GREEN =
exists($$CHECK_STAMP): CHECK_GREEN = $$cat($$CHECK_STAMP)
CHECK_TREE = $$system(sh $$PWD/scripts/source-digest.sh)
!equals(CHECK_GREEN, $$CHECK_TREE) {
    contains(XMATIC_VERSION_VALUE, "[0-9.]+-[0-9.]+") {
        error("scripts/check.sh is not green for these sources; no release build without it.")
    } else {
        warning("scripts/check.sh has not passed for these sources.")
    }
}

LIBS += $$CORE_LIB -lpthread -ldl -lm -lrt
PRE_TARGETDEPS += $$CORE_LIB

# --- echo canceller ---------------------------------------------------------
# webrtc-audio-processing (AEC3) and its abseil, cross-built on the host like the
# core; the targets carry neither. Its one source file needs C++17.
AEC_PRI = $$PWD/core/target/aec/$$RUST_TARGET/aec.pri
!exists($$AEC_PRI) {
    error("Echo canceller not built: $$AEC_PRI is missing. Run scripts/build-aec.sh first.")
}
include($$AEC_PRI)

AEC_SOURCES = src/echocanceller.cpp
aec.input = AEC_SOURCES
aec.output = ${QMAKE_FILE_BASE}.o
aec.commands = $(CXX) -c $(CXXFLAGS) -std=gnu++17 $(DEFINES) $(INCPATH) -o ${QMAKE_FILE_OUT} ${QMAKE_FILE_NAME}
aec.depends = $$PWD/src/echocanceller.h $$AEC_PRI
aec.variable_out = OBJECTS
QMAKE_EXTRA_COMPILERS += aec

# Installed to /usr/share/icons/hicolor/<size>/apps/ (see sailfishapp.prf).
SAILFISHAPP_ICONS = 86x86 108x108 128x128 172x172

# Lets the share dialog start the app when it is not already running. The file
# name has to be the D-Bus name, which Sailjail fixes; see the file itself.
dbusservice.files = org.xmatic.xmatic.service
dbusservice.path = /usr/share/dbus-1/services
INSTALLS += dbusservice

# The second activation entry: a push arriving while the app is closed. Same
# directory, different name — see the file itself for why it cannot be a child
# of the app's own name.
pushservice.files = org.unifiedpush.Connector.xmatic.service
pushservice.path = /usr/share/dbus-1/services
INSTALLS += pushservice

# The link handler. Its own file so the launcher grid keeps one xmatic; the app
# itself is started against the main desktop file, see the file for why.
urlhandler.files = harbour-xmatic-open-url.desktop
urlhandler.path = /usr/share/applications
INSTALLS += urlhandler

# The sandbox's leave to talk to the offline speech service, for a voice message
# converted to text on request. Sailjail reads permissions from this directory only.
speechpermission.files = XmaticSpeech.permission
speechpermission.path = /etc/sailjail/permissions
INSTALLS += speechpermission

# The audio policy's rule for the call streams: without it they are moved,
# muted and corked during a call. PulseAudio reads this directory only.
xpolicy.files = harbour-xmatic-xpolicy.conf
xpolicy.path = /etc/pulse/xpolicy.conf.d
INSTALLS += xpolicy

# One second of silence in Ogg/Opus: the check runs the real path with it.
voicecheck.files = data/voice-check.opus
voicecheck.path = /usr/share/$${TARGET}/data
INSTALLS += voicecheck

# English is the source language; the files below carry the translations.
# libsailfishapp loads the .qm matching the device locale and falls back to the
# source strings where there is none.
#
# EU official languages plus Russian, Norwegian Bokmål and Icelandic. English
# has a file of its own although it is the source language: picking it in the
# app has to override the automatic translator, and only a real .qm can do
# that. A language is listed here only once actually translated; review state
# per language is in translations/STATUS.md.
TRANSLATIONS += \
    translations/harbour-xmatic-ar.ts \
    translations/harbour-xmatic-bg.ts \
    translations/harbour-xmatic-cs.ts \
    translations/harbour-xmatic-da.ts \
    translations/harbour-xmatic-de.ts \
    translations/harbour-xmatic-el.ts \
    translations/harbour-xmatic-en.ts \
    translations/harbour-xmatic-es.ts \
    translations/harbour-xmatic-et.ts \
    translations/harbour-xmatic-fa.ts \
    translations/harbour-xmatic-fi.ts \
    translations/harbour-xmatic-fr.ts \
    translations/harbour-xmatic-ga.ts \
    translations/harbour-xmatic-hi.ts \
    translations/harbour-xmatic-hr.ts \
    translations/harbour-xmatic-hu.ts \
    translations/harbour-xmatic-is.ts \
    translations/harbour-xmatic-it.ts \
    translations/harbour-xmatic-ja.ts \
    translations/harbour-xmatic-lt.ts \
    translations/harbour-xmatic-lv.ts \
    translations/harbour-xmatic-mt.ts \
    translations/harbour-xmatic-nb.ts \
    translations/harbour-xmatic-nl.ts \
    translations/harbour-xmatic-pl.ts \
    translations/harbour-xmatic-pt.ts \
    translations/harbour-xmatic-ro.ts \
    translations/harbour-xmatic-ru.ts \
    translations/harbour-xmatic-sk.ts \
    translations/harbour-xmatic-sl.ts \
    translations/harbour-xmatic-sv.ts \
    translations/harbour-xmatic-zh_CN.ts \

# The QML rule check runs with every build, not when somebody remembers it: a
# second handler for one signal makes a page unloadable, and neither qmake nor
# qmllint says a word about it.
qmlcheck.commands = python3 -B $$PWD/scripts/qml-check.py $$PWD/qml
qmlcheck.depends =
QMAKE_EXTRA_TARGETS += qmlcheck
PRE_TARGETDEPS += qmlcheck

# What the platform does not have fails here, not on the device: JavaScript past
# ES5, and every property, handler and import against the target's type data.
qmlplatform.commands = python3 -B $$PWD/tools/qmlplatform/es5.py $$PWD/qml && \
    python3 -B $$PWD/tools/qmlplatform/check.py $$[QT_INSTALL_QML] $$PWD/qml && \
    python3 -B $$PWD/tools/qmlplatform/connections.py $$PWD
qmlplatform.depends =
QMAKE_EXTRA_TARGETS += qmlplatform
PRE_TARGETDEPS += qmlplatform

# The link handler's sandbox profile must grant what the app's does. It said so
# in a comment and was one entry short for two releases; the comment is now a
# check that fails the build.
desktopcheck.commands = python3 -B $$PWD/scripts/desktop-check.py $$PWD
desktopcheck.depends =
QMAKE_EXTRA_TARGETS += desktopcheck
PRE_TARGETDEPS += desktopcheck

DISTFILES += \
    LICENSE \
    README.md \
    harbour-xmatic.desktop \
    harbour-xmatic-open-url.desktop \
    XmaticSpeech.permission \
    harbour-xmatic-xpolicy.conf \
    data/voice-check.opus \
    rpm/harbour-xmatic.spec \
    icons/xmatic-logo.svg \
    qml/harbour-xmatic.qml \
    qml/cover/CoverPage.qml \
    qml/pages/AccountPage.qml \
    qml/pages/LoginPage.qml \
    qml/pages/QrLinkPage.qml \
    qml/pages/QrCodeView.qml \
    qml/pages/QrScanner.qml \
    qml/pages/SendQueueBanner.qml \
    qml/pages/SessionLockedPage.qml \
    qml/pages/SessionNewerPage.qml \
    qml/pages/SessionOfflinePage.qml \
    qml/pages/AboutPage.qml \
    qml/pages/RoomListPage.qml \
    qml/pages/RoomDelegate.qml \
    qml/pages/SpacesPage.qml \
    qml/pages/SpacePage.qml \
    qml/pages/SpaceColourPage.qml \
    qml/pages/CreateSpaceDialog.qml \
    qml/pages/AddToSpacePage.qml \
    qml/pages/MoveToSpacePage.qml \
    qml/pages/RoomPage.qml \
    qml/pages/Composer.qml \
    qml/pages/PollBlock.qml \
    qml/pages/LocationBlock.qml \
    qml/pages/LocationMap.qml \
    qml/pages/CameraCapturePage.qml \
    qml/pages/ShareLocationPage.qml \
    qml/pages/LinkPreviewCard.qml \
    qml/pages/LinkHighlight.qml \
    qml/pages/CreatePollDialog.qml \
    qml/pages/Composing.js \
    qml/pages/FormatBar.qml \
    qml/pages/AttachmentPickerPage.qml \
    qml/pages/ModeTab.qml \
    qml/pages/RoomInfoPage.qml \
    qml/pages/RoomSettingsPage.qml \
    qml/pages/SearchPage.qml \
    qml/pages/ShieldGlossaryPage.qml \
    qml/pages/AppearancePage.qml \
    qml/pages/EmojiFolderPage.qml \
    qml/pages/PrivacyPage.qml \
    qml/pages/BehaviourPage.qml \
    qml/pages/PushPage.qml \
    qml/pages/ColorField.qml \
    qml/pages/VerificationPage.qml \
    qml/pages/VerifyUserPage.qml \
    qml/pages/EncryptionPage.qml \
    qml/pages/RoomKeysPage.qml \
    qml/pages/DevicesPage.qml \
    qml/pages/RemoveDeviceDialog.qml \
    qml/pages/RoomAdminPage.qml \
    qml/pages/ServerAclPage.qml \
    qml/pages/KnockRequestsPage.qml \
    qml/pages/IdentityResetPage.qml \
    qml/pages/ErrorLogPage.qml \
    qml/pages/LogoutDialog.qml \
    qml/pages/EncryptStorageDialog.qml \
    qml/pages/WrapButton.qml \
    qml/pages/SecurityStatus.js \
    qml/pages/SecurityStatusPage.qml \
    qml/pages/SecurityLamp.qml \
    qml/pages/SecurityRow.qml \
    qml/pages/SecurityRows.qml \
    qml/pages/StorageBlockedPage.qml \
    qml/pages/SecretsHelpPage.qml \
    qml/pages/LanguagePage.qml \
    qml/pages/Formatting.js \
    qml/pages/MatrixLinks.js \
    qml/pages/LinkMarks.js \
    qml/pages/MessageBody.js \
    qml/pages/Strings.js \
    qml/pages/KeyboardHold.qml \
    qml/pages/Preview.js \
    qml/pages/ConfirmDialog.qml \
    qml/pages/ImageViewPage.qml \
    qml/pages/ForwardPage.qml \
    qml/pages/RecipientGate.qml \
    qml/pages/ShareToRoomPage.qml \
    qml/pages/MessageActionsPage.qml \
    qml/pages/ReactionDialog.qml \
    qml/pages/EmojiItem.qml \
    qml/pages/Emoji.js \
    qml/pages/RoomActionsPage.qml \
    qml/pages/Avatar.qml \
    qml/pages/VideoPage.qml \
    qml/pages/JoinRoomDialog.qml \
    qml/pages/NewChatDialog.qml \
    qml/pages/CreateRoomDialog.qml \
    qml/pages/InviteToRoomDialog.qml \
    qml/pages/DirectoryPage.qml \
    qml/pages/AddDirectoryServerDialog.qml \
    qml/pages/PinnedMessagesPage.qml \
    qml/pages/MemberListPage.qml \
    qml/pages/MentionInput.qml \
    qml/pages/MentionPicker.qml \
    qml/pages/MemberProfilePage.qml \
    qml/pages/PowerLevelDialog.qml \
    qml/pages/IgnoredUsersPage.qml \
    qml/pages/LeftRoomsPage.qml \
    qml/pages/BannedMembersPage.qml \
    qml/pages/BanUserDialog.qml \
    qml/pages/ReportDialog.qml \
    qml/pages/ThreadPage.qml \
    qml/pages/CallPage.qml \
    qml/pages/SendMediaPage.qml

lupdate_only {
    SOURCES += qml/*.qml qml/cover/*.qml qml/pages/*.qml qml/pages/*.js
}
