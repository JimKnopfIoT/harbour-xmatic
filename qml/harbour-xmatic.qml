import QtQuick 2.0
import Sailfish.Silica 1.0
import QtMultimedia 5.6
import Nemo.Notifications 1.0
import Nemo.KeepAlive 1.2
import Sailfish.Share 1.0

import "pages"
import "pages/SecurityStatus.js" as SecurityStatus
import "pages/MatrixLinks.js" as MatrixLinks
import "pages/Preview.js" as Preview

ApplicationWindow {
    id: app

    // Which root page is up, so it is only exchanged when it really changes.
    // Assigned once, never bound: a binding would beat `showPageFor` to the change.
    property string shownRoot: ""

    // Whether the security page has already been offered in this run. Once per
    // app start — it leads, it does not nag.
    property bool securityShown: false

    // A room from a tapped push banner, opened once the home page is up.
    property string pendingPushRoom: ""

    function queuePushRoom(roomId) {
        if (roomId.length === 0) {
            return
        }
        pendingPushRoom = roomId
        pendingPushRoomLife.restart()
        openPendingPushRoom()
    }

    function openPendingPushRoom() {
        if (pendingPushRoom.length === 0 || matrix.sessionState !== "signed-in"
                || pageStack.busy || pendingRoot !== "" || shownRoot !== rootFor("signed-in")) {
            return
        }
        var roomId = pendingPushRoom
        pendingPushRoom = ""
        pendingPushRoomLife.stop()
        openBannerRoom(roomId)
    }

    // One turn of the event loop, so the root swap has happened.
    Timer {
        id: pushRoomLater
        interval: 1
        onTriggered: app.openPendingPushRoom()
    }

    Timer {
        id: pendingPushRoomLife
        interval: 30000
        onTriggered: app.pendingPushRoom = ""
    }

    // Decided here rather than corrected a moment later: the login page must not
    // flash up on a device that has to be told what to install.
    initialPage: Qt.resolvedUrl(matrix.storageBlocked
                                ? "pages/StorageBlockedPage.qml"
                                : "pages/LoginPage.qml")
    cover: Qt.resolvedUrl("cover/CoverPage.qml")

    // Silica's default is AutoText, which every Label inherits - a display name of
    // `<img src=http://…>` fetched a remote picture on sight.
    _defaultLabelFormat: Text.PlainText
    // Never assign `defaultAllowedOrientations`: it is read-only in Silica and
    // assigning it makes the whole window fail to load, white screen.
    allowedOrientations: defaultAllowedOrientations
    // The writable door: every Page without its own declaration binds to this
    // (Silica Page.qml) - the platform pickers' sub-pages included.
    _defaultPageOrientations: Orientation.All

    // The root a `replaceAbove` is still owed. Silica drops a push issued during a
    // transition, and the login page then never appears at all.
    property string pendingRoot: ""

    // What another app shared, until there is somewhere to put it. A share can
    // arrive before the session is restored, and a push mid-transition is dropped.
    property var pendingShare: null

    function deliverShare() {
        if (!pendingShare || matrix.sessionState !== "signed-in" || pageStack.busy) {
            return
        }
        var share = pendingShare
        pendingShare = null
        pageStack.push(Qt.resolvedUrl("pages/ShareToRoomPage.qml"), share)
    }

    function rootFor(state) {
        // Before anything else and before any login: nothing on the device and no key
        // to be had. Signing in here would create the plaintext store.
        if (matrix.storageBlocked) {
            return Qt.resolvedUrl("pages/StorageBlockedPage.qml")
        }
        // An encrypted session whose key is not at hand is not "no session": its page
        // retries, and never leads into a login that would clear the store.
        if (state === "locked") {
            return Qt.resolvedUrl("pages/SessionLockedPage.qml")
        }
        // Stored data that could not be read back: same reasoning, its page
        // rebuilds what the next sync restores and keeps the device.
        if (state === "unreadable") {
            return Qt.resolvedUrl("pages/StoreUnreadablePage.qml")
        }
        // Offline is still a session: a login here would start a new device.
        if (state === "offline") {
            return Qt.resolvedUrl("pages/SessionOfflinePage.qml")
        }
        if (state === "newer") {
            return Qt.resolvedUrl("pages/SessionNewerPage.qml")
        }
        if (state !== "signed-in") {
            return Qt.resolvedUrl("pages/LoginPage.qml")
        }
        // The home page is the user's choice; the other one is reachable from
        // it with a sideways swipe (each home page attaches its sibling).
        return settings.startPage === "spaces" ? Qt.resolvedUrl("pages/SpacesPage.qml")
                                             : Qt.resolvedUrl("pages/RoomListPage.qml")
    }

    // Only a home page carries `isHome`; the login and locked pages have no
    // such property.
    function propsFor(root) {
        return root === Qt.resolvedUrl("pages/LoginPage.qml")
                || root === Qt.resolvedUrl("pages/SessionLockedPage.qml")
                || root === Qt.resolvedUrl("pages/StoreUnreadablePage.qml")
                || root === Qt.resolvedUrl("pages/SessionOfflinePage.qml")
                || root === Qt.resolvedUrl("pages/SessionNewerPage.qml")
                || root === Qt.resolvedUrl("pages/StorageBlockedPage.qml") ? {} : { isHome: true }
    }

    function showPageFor(state) {
        var root = rootFor(state)
        if (root === shownRoot) {
            return
        }
        shownRoot = root
        if (pageStack.busy) {
            pendingRoot = root
        } else {
            pageStack.replaceAbove(null, root, propsFor(root))
        }
    }

    // Offers the security page once per run, and never over an unanswered state:
    // interrupting somebody over "unknown" is a claim the app cannot back.
    function maybeShowSecurity() {
        if (securityShown || matrix.storageBlocked) {
            return
        }
        if (matrix.sessionState !== "signed-in") {
            return
        }
        if (!SecurityStatus.known(matrix) || !SecurityStatus.needsAttention(matrix)) {
            return
        }
        if (pageStack.busy) {
            // Retried from onBusyChanged; a push during a transition is
            // dropped silently and the page would never appear.
            return
        }
        securityShown = true
        pageStack.push(Qt.resolvedUrl("pages/SecurityStatusPage.qml"))
    }

    // Joins fail long after their dialog closed. A followed upgrade opens here: the
    // old room may have been reached from the chat list, a space or a search.
    Connections {
        target: matrix.joins
        onFailed: Notices.show(message, Notice.Long, Notice.Bottom)
        onSuccessorReady: {
            if (roomId.length > 0) {
                pageStack.push(Qt.resolvedUrl("pages/RoomPage.qml"),
                               { roomId: roomId, roomName: "" })
            }
        }
    }

    // From the dialog and from `/invite`: the person is invited, something stayed behind.
    Connections {
        target: matrix.invitations
        onIncomplete: Notices.show(note === "noMessage"
                                   ? qsTr("Invited, but the server did not take the message.")
                                   : qsTr("Invited, but the keys to the earlier messages could not be handed over."),
                                   Notice.Long, Notice.Bottom)
    }

    // A report outlives the page it was made on: a declined invitation pops it.
    Connections {
        target: matrix.reports
        onDone: Notices.show(message, Notice.Long, Notice.Bottom)
        onFailed: Notices.show(message, Notice.Long, Notice.Bottom)
    }

    Connections {
        target: pageStack
        // One handler, both jobs: QML refuses a type that binds the same signal twice
        // and the page then fails to load.
        onBusyChanged: {
            if (!pageStack.busy && app.pendingRoot !== "") {
                var root = app.pendingRoot
                app.pendingRoot = ""
                pageStack.replaceAbove(null, root, app.propsFor(root))
            }
            if (!pageStack.busy) {
                app.deliverShare()
                app.maybeShowSecurity()
                // Last, so a room asked for by a link comes to rest above the
                // security page rather than under it: the link is what the user
                // just tapped.
                app.openPendingLinkPage()
                app.openPendingPushRoom()
            }
        }
    }

    // Not while the gate is up: a restore on an empty device answers "none" and
    // would take the app to the login page.
    Component.onCompleted: {
        // An assignment, not a binding - see the note on the property.
        shownRoot = rootFor(matrix.sessionState)
        if (!matrix.storageBlocked) {
            matrix.restoreSession()
        }
        // A link the app was started for. It waits for the session the restore
        // above is fetching - opening a room needs one.
        matrix.push.openBanner(activation.takePendingPushBanner())
        app.startupLink = activation.takePendingLink()
        if (app.startupLink.length > 0) {
            startupLinkLife.restart()
        }
    }

    /// The link this start was asked for, until there is a session to open it
    /// in. There is no state to wait for by name - a restore answers `none`,
    /// `locked`, `unreadable` or `signed-in`, and `none` is also what a start
    /// without a session says - so the wait is bounded by time instead.
    property string startupLink: ""

    Timer {
        id: startupLinkLife

        // Long enough for a restore over a slow line, short enough that a link
        // is never acted on after a login the user did for another reason.
        interval: 30000
        onTriggered: app.startupLink = ""
    }

    Connections {
        target: matrix

        onSessionChanged: {
            pushRoomLater.restart()
            if (app.startupLink.length === 0 || matrix.sessionState !== "signed-in") {
                return
            }
            var link = app.startupLink
            app.startupLink = ""
            startupLinkLife.stop()
            app.openMatrixLink(link)
        }
    }

    // A push banner's key resolves once its room is known, often after the restore.
    Connections {
        target: matrix.push

        onBannerRoomReady: app.queuePushRoom(roomId)
    }

    // The banner tap and the launcher's hand-over. A banner carries an opaque
    // key: which room is meant is this app's knowledge, not the caller's.
    Connections {
        target: activation

        onRaiseRequested: app.activate()

        onPushBannerRequested: {
            app.activate()
            matrix.push.openBanner(key)
        }

        // A link tapped in another app. What it may be was narrowed in
        // AppService; what it means is decided here, by the same reader the
        // timeline's own links go through.
        onLinkRequested: app.openMatrixLink(link)
    }

    /// A Matrix address from outside: shown, never acted on. A room the user is
    /// in opens, one they are not in asks first, and a person leads to the
    /// dialog that names the address - the same three answers a link inside a
    /// conversation gets, decided in `RoomPage`.
    function openMatrixLink(link) {
        var target = MatrixLinks.parse(link)
        if (!target) {
            return
        }
        // Before a session there is nothing to open the link in - and a start the
        // link itself woke is exactly that case: the app comes up because of it,
        // long before the restore is through. So it waits, bounded by the timer,
        // rather than being dropped.
        if (matrix.sessionState !== "signed-in") {
            app.startupLink = link
            startupLinkLife.restart()
            return
        }
        if (target.kind === "user") {
            app.pushWhenSettled("pages/NewChatDialog.qml", { prefill: target.id })
            return
        }
        app.pendingLinkAddress = target.id
        matrix.resolveRoom(target.id, true)
    }

    /// What a failed "New chat" was to say: the dialog offers it again.
    property var unsentInvitation: null

    /// The address a link from outside asked about, until the core has answered.
    property string pendingLinkAddress: ""

    /// What a link decided on, until the page stack will keep it. A session
    /// coming up replaces the root page, and a push made while that runs is
    /// thrown away with the page it was pushed onto - measured: the room was
    /// resolved and the dialog pushed, and the user stood in the room list.
    property var pendingLinkPage: null

    function pushWhenSettled(url, properties) {
        app.pendingLinkPage = { "url": url, "properties": properties }
        app.openPendingLinkPage()
    }

    function openPendingLinkPage() {
        if (!app.pendingLinkPage || pageStack.busy) {
            // Retried from onBusyChanged, the same way the security page waits -
            // a push during a transition is dropped silently.
            return
        }
        var page = app.pendingLinkPage
        app.pendingLinkPage = null
        pageStack.push(Qt.resolvedUrl(page.url), page.properties)
    }

    Connections {
        target: matrix

        onRoomResolved: {
            // Only the answer to this request: pages resolve links of their own.
            if (!local || app.pendingLinkAddress.length === 0
                    || address !== app.pendingLinkAddress.trim()) {
                return
            }
            app.pendingLinkAddress = ""
            console.warn("xmatic: link room resolved, joined:", joined)
            if (joined) {
                app.pushWhenSettled("pages/RoomPage.qml",
                                    { roomId: roomId, roomName: "" })
                return
            }
            // Never from the link itself: a tap in a stranger's app must not put
            // the user into a room, and the dialog is where that is decided.
            app.pushWhenSettled("pages/JoinRoomDialog.qml", { prefill: address })
        }

        // Could not be looked up is not "does not exist": a cold start asks before
        // the first sync is through. The user asked for it, so the dialog comes up.
        onRoomResolveFailed: {
            if (!local || app.pendingLinkAddress.length === 0
                    || address !== app.pendingLinkAddress.trim()) {
                return
            }
            var asked = app.pendingLinkAddress
            app.pendingLinkAddress = ""
            console.warn("xmatic: link room could not be resolved")
            app.pushWhenSettled("pages/JoinRoomDialog.qml", { prefill: asked })
        }
    }

    // Opens the room of a tapped banner. Not while the session is restoring.
    function openBannerRoom(roomId) {
        if (roomId.length === 0 || matrix.sessionState !== "signed-in") {
            return
        }
        var current = pageStack.currentPage
        // A call takes precedence over everything; the room can wait.
        if (current && current.objectName === "callPage") {
            return
        }
        // Already there: raising the window was the whole job, and pushing a
        // second copy of the room would stack it on itself.
        if (current && current.objectName === "roomPage" && current.roomId === roomId) {
            return
        }
        // An invitation is notified like a message but has no conversation: opened
        // as a joined room it shows a failed timeline and no way to accept.
        var invited = matrix.roomInvited(roomId)
        // Coming from another room, the new one takes its place: swiping back belongs
        // in the chat list, not in the room the notification pulled the user out of.
        if (current && current.objectName === "roomPage") {
            pageStack.replace(Qt.resolvedUrl("pages/RoomPage.qml"),
                              { roomId: roomId, roomName: "", invited: invited })
            return
        }
        pageStack.push(Qt.resolvedUrl("pages/RoomPage.qml"),
                       { roomId: roomId, roomName: "", invited: invited })
    }

    // Incoming shares from other apps. The dialog finds xmatic through the
    // X-Share Method block and calls this object over D-Bus.
    ShareProvider {
        method: "room"
        // The app owns its D-Bus name itself: without this the object is registered
        // and the name is not, and the dialog starts a second copy.
        registerName: true
        capabilities: ["text/x-url", "text/plain",
                       "image/*", "video/*", "audio/*", "application/*"]

        onTriggered: {
            if (resources.length === 0) {
                return
            }

            // Only the first item: the desktop file does not claim to support
            // multiple files, so the dialog never sends more than one.
            var resource = resources[0]
            var share = { "body": "", "path": "", "mimeType": "" }
            if (resource.type === ShareResource.FilePathType) {
                // Whatever asked for the share names the file, and a path inside this app's
                // own directories is refused - token and crypto store live there.
                share.path = matrix.shareableFile(resource.filePath)
                             ? resource.filePath : ""
                share.mimeType = matrix.mimeTypeForPath(resource.filePath)
            } else {
                share.body = resource.data
            }

            // Kind only, never the content: this tells "nothing arrived" apart
            // from "it arrived and the app did nothing with it".
            console.log("xmatic: share received,",
                        share.path.length > 0 ? share.mimeType : "text")

            app.pendingShare = share
            // The share may have started the app, or found it in the
            // background; either way the room list has to be on screen.
            app.activate()
            app.deliverShare()
        }
    }

    // Sailfish suspends idle devices: without a scheduled wake-up the sync
    // connection drops while the screen is off.
    BackgroundJob {
        id: backgroundSync

        frequency: BackgroundJob.FiveMinutes
        onTriggered: catchUp.restart()
    }

    // Being awake is all the core needs; the sync service catches up on its
    // own. This just keeps the device from suspending again immediately.
    Timer {
        id: catchUp

        interval: 8000
        onTriggered: backgroundSync.finished()
    }

    Connections {
        target: Qt.application
        onStateChanged: {
            if (Qt.application.state === Qt.ApplicationActive) {
                backgroundSync.enabled = false
                // Room banners stay until their room is read; notices go.
                matrix.push.adoptBanners()
            } else {
                backgroundSync.enabled = matrix.sessionState === "signed-in"
            }
        }
    }

    // A ringing call is not a message and the system has no category for it, so
    // the app rings itself - four tones and stop.
    Audio {
        id: ringer

        source: "file:///usr/share/sounds/jolla-ringtones/stereo/jolla-ringtone.ogg"
        loops: Audio.Infinite
        volume: 0.8
    }

    Notification {
        id: callNotification

        appName: "xmatic"
        category: "x-nemo.messaging.im"
        appIcon: "/usr/share/icons/hicolor/86x86/apps/harbour-xmatic.png"
        // Stays in the event feed: the banner is gone in a moment, and a
        // missed call has to leave a trace.
        isTransient: false
        urgency: Notification.Critical
        remoteActions: [{
            "name": "default",
            "service": "org.xmatic.xmatic",
            "path": "/org/xmatic/xmatic",
            "iface": "org.xmatic.xmatic",
            "method": "activate"
        }]
    }

    // Why a call ended badly, once the page is gone. The page used to be held
    // open for this and that was worse: an incoming call finds the old page in
    // its way and cannot be answered. A banner needs nothing to be dismissed,
    // and the text is the engine's own - already translated.
    Notification {
        id: callFailure

        appName: "xmatic"
        category: "x-nemo.messaging.im"
        appIcon: "/usr/share/icons/hicolor/86x86/apps/harbour-xmatic.png"
        isTransient: true
    }

    Connections {
        target: matrix.calls

        onFailureChanged: {
            if (matrix.calls.failure.length === 0) {
                return
            }
            callFailure.close()
            callFailure.summary = matrix.calls.failure
            callFailure.previewSummary = matrix.calls.failure
            callFailure.publish()
        }

        // A ringing phone has to be answerable from wherever the user is.
        onIncomingCall: {
            if (pageStack.currentPage.objectName !== "callPage") {
                pageStack.push(Qt.resolvedUrl("pages/CallPage.qml"))
            }
            activation.raiseWindow()

            callNotification.summary = !settings.notificationPreview
                                       ? qsTr("Incoming call")
                                       : matrix.calls.videoOffered
                                       || matrix.calls.videoRefused
                                       ? qsTr("Incoming video call")
                                       : qsTr("Incoming call")
            // Who is calling only where the user asked for message text: the
            // banner shows on the lock screen either way.
            callNotification.body = settings.notificationPreview ? peer : ""
            callNotification.previewSummary = callNotification.summary
            callNotification.previewBody = callNotification.body
            // The tone hangs off the category; the push rules may want none.
            callNotification.category = audible ? "x-nemo.messaging.im" : "im.received"
            callNotification.publish()
            if (audible) {
                ringer.play()
            }
        }

        // Answered, declined, or the caller gave up: the ring stops with the
        // ringing state, whichever way it ended. The property's own notify signal.
        onCallChanged: {
            if (matrix.calls.state !== "ringing") {
                ringer.stop()
                callNotification.close()
            }
        }
    }

    Connections {
        target: matrix

        onSessionChanged: {
            app.showPageFor(matrix.sessionState)
            if (matrix.sessionState === "none") {
                app.unsentInvitation = null
            }
            if (matrix.sessionState === "signed-in") {
                matrix.refreshEncryptionStatus()
                matrix.refreshStorageStatus()
                // A share that arrived while the session was still being
                // restored now has a room list to be offered.
                app.deliverShare()
            } else {
                // A sign-out ends the run as far as this is concerned: the
                // next session is a new device and gets asked again.
                app.securityShown = false
            }
        }

        // Both jobs in one handler each: QML refuses a type that binds the
        // same signal twice, and the page then fails to load.
        onEncryptionChanged: app.maybeShowSecurity()

        onStorageChanged: {
            // The gate can open or close under the running app — the retry on
            // the blocked page asks the secrets storage again.
            app.showPageFor(matrix.sessionState)
            app.maybeShowSecurity()
        }

        // The login itself happens in the browser; the core is waiting on a
        // loopback listener for the redirect.
        onLoginUrlReady: Qt.openUrlExternally(url)

        onRoomActivity: {
            // The room's name is content - in a direct chat it is the other person. Same
            // switch as the text, because the banner shows on the lock screen.
            var summary = settings.notificationPreview ? roomName : qsTr("New message")
            // The count is the default, the message only where the user allowed it.
            // Non-text events are named by kind, and an undecryptable one says so.
            var preview = settings.notificationPreview ? Preview.line(previewKind, previewText) : ""
            var body = preview.length > 0 ? preview
                    : mentions > 0
                      ? qsTr("%n mention(s)", "", mentions)
                      : qsTr("%n new message(s)", "", unread)
            // One banner per room; `audible` is the rule's, the device switches apply after.
            matrix.push.raiseBanner(roomId, summary, body, audible, unread)
        }

        // A direct chat is requested from several places, so the navigation lives
        // here - on the room list page it was dead when the user came via spaces.
        onDirectChatReady: {
            app.unsentInvitation = null
            if (note === "existing") {
                Notices.show(qsTr("You already have a chat with this person. Your message is in the input line."),
                             Notice.Long, Notice.Bottom)
            } else if (note === "noMessage") {
                Notices.show(qsTr("The server did not take the message with the invitation. It is in the input line."),
                             Notice.Long, Notice.Bottom)
            } else if (note === "unconfirmed") {
                Notices.show(qsTr("The server has not confirmed the invitation yet."),
                             Notice.Long, Notice.Bottom)
            }
            if (roomId.length > 0) {
                pageStack.push(Qt.resolvedUrl("pages/RoomPage.qml"), {
                    roomId: roomId,
                    roomName: "",
                    offeredText: note === "existing" || note === "noMessage" ? message : ""
                })
            }
        }

        onAddressDoubted: app.pushWhenSettled("pages/AddressDialog.qml", {
            typed: typed,
            suggestions: suggestions,
            invite: function(address) {
                if (roomId.length > 0) {
                    matrix.inviteToRoom(roomId, address)
                } else {
                    matrix.startDirectChat(address, message)
                }
            },
            dropped: function() {
                if (message.length > 0) {
                    app.unsentInvitation = { "userId": typed, "message": message }
                }
            }
        })

        onDirectChatFailed: {
            app.unsentInvitation = { "userId": userId, "message": message }
            Notices.show(error, Notice.Long, Notice.Bottom)
        }

        // A freshly created room opens right away. Its name comes back with the reply,
        // so the header is right before the first diff arrives.
        onRoomCreated: {
            if (roomId.length > 0) {
                pageStack.push(Qt.resolvedUrl("pages/RoomPage.qml"),
                               { roomId: roomId, roomName: name,
                                 encrypted: encrypted })
            }
        }

        // A verification request is time limited, so it takes the screen
        // rather than waiting to be discovered in a menu.
        onVerificationChanged: {
            if (matrix.verificationState === "requested"
                    && pageStack.currentPage.objectName !== "verificationPage") {
                pageStack.push(Qt.resolvedUrl("pages/VerificationPage.qml"))
            }
        }
    }
}
