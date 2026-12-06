import QtQuick 2.0
import Sailfish.Silica 1.0

// Linking devices by QR code (MSC4108), both roles on one page: "login" signs
// this device in from one already signed in, "grant" lets a new device in.
// Either side may show the code or scan the other's.
Page {
    id: page

    allowedOrientations: Orientation.All

    property string role: "login"
    property string homeserver
    // show or scan; who shows the code types the other side's two digits
    property string mode: "show"
    // empty while starting; then code, scanning, scanned, check, waiting,
    // auth, syncing, done
    property string stage
    property int codeSize
    property string codeModules
    property string checkCode
    property string userCode
    property string authUrl
    property string failure
    property bool checkSent
    property bool authOpened
    property bool authShown
    property bool continued
    readonly property string authHost: authUrl.split("/").length > 2 ? authUrl.split("/")[2] : ""
    // Header and text above the code: what is left of the shorter side, landscape included.
    readonly property real codeSide: Math.min(width - 2 * Theme.horizontalPageMargin,
                                              height - 2 * Theme.itemSizeLarge)

    readonly property bool working: failure.length === 0 && stage !== "done"

    function begin() {
        stage = mode === "scan" ? "scanning" : ""
        failure = ""
        checkSent = false
        authOpened = false
        authShown = false
        continued = false
        checkField.text = ""
        if (mode === "show") {
            if (role === "login") {
                matrix.startQrLogin(homeserver)
            } else {
                matrix.qrLink.startGrant()
            }
        }
    }

    function stop() {
        if (role === "login") {
            matrix.abortLogin()
        } else {
            matrix.qrLink.cancelGrant()
        }
    }

    // Only a shown code has something running; a new start replaces it by itself,
    // and a cancel sent next to it could overtake the start.
    function switchTo(newMode) {
        if (newMode === mode) {
            return
        }
        if (mode === "show") {
            stop()
        }
        mode = newMode
        begin()
    }

    function confirm() {
        if (matrix.qrLink.sendCheckCode(checkField.text)) {
            checkSent = true
            checkField.focus = false
        }
    }

    Component.onCompleted: begin()
    // Leaving stops what has not reached the server's tokens yet; a sign-in past
    // that point ends in the room list, and stopping it would undo it.
    Component.onDestruction: {
        var early = stage === "" || stage === "code" || stage === "scanning"
                    || stage === "scanned" || stage === "check" || stage === "unrenderable"
                    || stage === "waiting"
        if (failure.length === 0 && (role === "grant" ? stage !== "done" : early)) {
            stop()
        }
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        PullDownMenu {
            MenuItem {
                text: page.mode === "show" ? qsTr("Scan a code instead") : qsTr("Show a code instead")
                visible: page.working && page.stage !== "auth" && page.stage !== "syncing"
                onClicked: page.switchTo(page.mode === "show" ? "scan" : "show")
            }
            MenuItem {
                text: qsTr("Cancel")
                onClicked: {
                    page.stop()
                    pageStack.pop()
                }
            }
        }

        Column {
            id: column
            width: parent.width
            spacing: Theme.paddingLarge

            PageHeader {
                title: page.role === "login" ? qsTr("Link with a signed-in device")
                                             : qsTr("Link a new device")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                visible: page.failure.length === 0
                         && (page.stage === "" || page.stage === "code" || page.stage === "scanning")
                text: {
                    if (page.mode === "scan") {
                        return page.role === "login"
                               ? qsTr("On the signed-in device, choose to link a new device and show its code, then point the camera at it.")
                               : qsTr("On the new device, choose to sign in with a QR code (in xmatic: %1), then point the camera at its code.").arg(qsTr("Link with a signed-in device"))
                    }
                    return page.role === "login"
                           ? qsTr("On a device that is already signed in, choose to link a new device and scan this code.")
                           : qsTr("On the new device, choose to sign in with a QR code (in xmatic: %1) and scan this code.").arg(qsTr("Link with a signed-in device"))
                }
            }

            // Scanning hands over the account: no check code protects this side.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.secondaryHighlightColor
                font.pixelSize: Theme.fontSizeSmall
                visible: page.role === "grant" && page.mode === "scan" && page.stage === "scanning"
                         && page.failure.length === 0
                text: qsTr("Only scan a code shown by a device in your own hands. The device you link gets your account and your keys.")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                visible: page.stage === "unrenderable" && page.failure.length === 0
                text: qsTr("The code could not be drawn. Scan the other device's code instead.")
            }

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                size: BusyIndicatorSize.Large
                running: page.failure.length === 0
                         && (page.stage === "" || page.stage === "waiting" || page.stage === "syncing"
                             || (page.stage === "scanned" && page.checkSent))
                visible: running
            }

            QrCodeView {
                anchors.horizontalCenter: parent.horizontalCenter
                width: page.codeSide
                visible: page.stage === "code" && page.failure.length === 0
                size: page.codeSize
                modules: page.codeModules
            }

            QrScanner {
                anchors.horizontalCenter: parent.horizontalCenter
                width: page.codeSide
                active: page.stage === "scanning" && page.failure.length === 0
                        && page.status === PageStatus.Active && Qt.application.active
                visible: active
            }

            // This side showed the code: the other side's two digits are typed here.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.stage === "scanned" && !page.checkSent && page.failure.length === 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: qsTr("Enter the two digits the other device shows:")
            }

            TextField {
                id: checkField
                width: parent.width
                visible: page.stage === "scanned" && !page.checkSent && page.failure.length === 0
                label: qsTr("Check code")
                placeholderText: qsTr("Check code")
                inputMethodHints: Qt.ImhDigitsOnly
                validator: RegExpValidator { regExp: /^[0-9]{0,2}$/ }
                EnterKey.enabled: text.length === 2
                EnterKey.onClicked: page.confirm()
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: checkField.visible
                enabled: checkField.text.length === 2
                label: qsTr("Confirm")
                onClicked: page.confirm()
            }

            // This side scanned: the digits go the other way.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.stage === "check" && page.failure.length === 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: qsTr("Enter these two digits on the other device:")
            }

            Label {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.stage === "check" && page.failure.length === 0
                font.pixelSize: Theme.fontSizeHuge
                font.family: "Monospace"
                color: Theme.primaryColor
                text: page.checkCode
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: (page.stage === "waiting" || (page.stage === "scanned" && page.checkSent))
                         && page.failure.length === 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: page.userCode.length > 0
                      ? qsTr("Confirm the sign-in on the other device. If it asks for a code, it is %1.").arg(page.userCode)
                      : qsTr("Confirm the sign-in on the other device.")
            }

            // The grant: the homeserver asks on its own page whether the new device may in.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.stage === "auth" && page.failure.length === 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: qsTr("Your account server %1 asks on its own page whether the new device may sign in. Confirm it there, then come back.").arg(page.authHost)
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.stage === "auth" && page.failure.length === 0
                label: qsTr("Open the page")
                onClicked: {
                    page.authOpened = true
                    Qt.openUrlExternally(page.authUrl)
                }
            }

            // Where this browser cannot show the page: open the address on another device.
            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.stage === "auth" && page.failure.length === 0 && !page.authShown
                label: qsTr("Show the address")
                onClicked: page.authShown = true
            }

            TextArea {
                width: parent.width
                visible: page.stage === "auth" && page.failure.length === 0 && page.authShown
                readOnly: true
                wrapMode: Text.WrapAnywhere
                text: page.authUrl
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.stage === "auth" && page.failure.length === 0
                enabled: (page.authOpened || page.authShown) && !page.continued
                label: qsTr("Confirmed, go on")
                onClicked: {
                    page.continued = true
                    matrix.qrLink.continueGrant()
                }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.stage === "syncing" && page.failure.length === 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: qsTr("Bringing over the keys…")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.stage === "done"
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: qsTr("The new device is signed in and verified.")
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.stage === "done"
                label: qsTr("Done")
                onClicked: pageStack.pop()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: page.failure.length > 0
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                text: page.failure
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.failure.length > 0
                label: qsTr("Start again")
                onClicked: page.begin()
            }
        }

        VerticalScrollDecorator { }
    }

    Connections {
        target: matrix.qrLink
        onScanned: {
            if (page.stage !== "scanning") {
                return
            }
            page.stage = ""
            if (page.role === "login") {
                matrix.startQrLogin(page.homeserver, payload)
            } else {
                matrix.qrLink.startGrant(payload)
            }
        }
        onProgress: {
            if (role !== page.role && role !== "link") {
                return
            }
            // The camera waits for a code: what arrives is the tail of the shown one.
            if (page.stage === "scanning" && stage !== "failed") {
                return
            }
            if (stage === "failed") {
                page.failure = message
                return
            }
            page.stage = stage
            if (stage === "code") {
                page.codeSize = size
                page.codeModules = modules
            } else if (stage === "check") {
                page.checkCode = code
            } else if (stage === "waiting") {
                page.userCode = code
            } else if (stage === "auth") {
                page.authUrl = url
            }
        }
    }

    Connections {
        target: matrix
        onLoginFailed: {
            if (page.role === "login") {
                page.failure = message
            }
        }
    }
}
