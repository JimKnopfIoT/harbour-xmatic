import QtQuick 2.0
import Sailfish.Silica 1.0

// The last way out: a new identity when the recovery key is lost and no
// verified device is left. Attached to the security page, not offered anywhere
// else; red, a switch to arm it, and a dialog before anything happens.
Page {
    id: page

    allowedOrientations: Orientation.All

    property string message: ""
    property bool messageIsError: false
    property bool finished: false

    Component.onDestruction: passwordField.text = ""
    readonly property bool appForeground: Qt.application.active
    onAppForegroundChanged: if (!appForeground) passwordField.text = ""

    Connections {
        target: matrix.identityReset
        onDone: {
            page.finished = true
            armSwitch.checked = false
            page.message = leftovers
                    ? qsTr("This device holds a new identity, but the old key backup could not be removed. Set up a new key backup now and verify your other devices again.")
                    : qsTr("Done. This device holds a new identity. Set up a new key backup now and verify your other devices again.")
            page.messageIsError = false
        }
        onFailed: {
            page.message = message
            page.messageIsError = true
        }
        onApprovalUrlChanged: {
            if (matrix.identityReset.approvalUrl.length > 0) {
                Qt.openUrlExternally(matrix.identityReset.approvalUrl)
            }
        }
    }

    function start() {
        var password = matrix.identityReset.needsPassword ? passwordField.text : ""
        passwordField.text = ""
        page.message = ""
        matrix.identityReset.start(password)
        password = ""
    }

    function confirm() {
        var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
            question: qsTr("Really reset your identity?"),
            subject: qsTr("Encryption identity"),
            explanation: qsTr("Your key backup on the server is deleted. Messages you cannot read now stay unreadable for good, and every person and device has to verify you again."),
            acceptLabel: qsTr("Reset")
        })
        dialog.accepted.connect(page.start)
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column

            width: page.width
            spacing: Theme.paddingLarge

            PageHeader {
                title: qsTr("Reset identity")
            }

            Rectangle {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                height: warning.height + 2 * Theme.paddingMedium
                radius: Theme.paddingSmall
                color: "transparent"
                border.width: Math.round(Theme.paddingSmall / 2)
                border.color: Theme.errorColor

                Label {
                    id: warning

                    x: Theme.paddingMedium
                    y: Theme.paddingMedium
                    width: parent.width - 2 * Theme.paddingMedium
                    wrapMode: Text.Wrap
                    color: Theme.errorColor
                    font.pixelSize: Theme.fontSizeSmall
                    text: qsTr("Only for when your recovery key is lost and none of your other devices is verified. A reset cannot be undone: the key backup on the server is deleted, encrypted history this device cannot read now is lost, and everybody who verified you sees a warning until they verify you again.")
                }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("If you still have the recovery key or a verified device, go back and use that instead.")
            }

            TextSwitch {
                id: armSwitch

                enabled: !matrix.identityReset.busy && !page.finished
                text: qsTr("I understand and want to reset")
                description: qsTr("Arms the button below.")
            }

            PasswordField {
                id: passwordField

                width: parent.width
                visible: matrix.identityReset.needsPassword
                showEchoModeToggle: false
                label: qsTr("Your password")
                placeholderText: qsTr("Your password")
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData | Qt.ImhNoAutoUppercase
                enabled: !matrix.identityReset.busy
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                color: Theme.errorColor
                label: qsTr("Reset identity")
                enabled: armSwitch.checked && !matrix.identityReset.busy
                         && (!matrix.identityReset.needsPassword || passwordField.text.length > 0)
                onClicked: page.confirm()
            }

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                size: BusyIndicatorSize.Medium
                running: matrix.identityReset.busy
                visible: running
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: matrix.identityReset.approvalUrl.length > 0
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.highlightColor
                text: qsTr("Approve the reset on your account page in the browser, then come back. This page waits.")
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: matrix.identityReset.approvalUrl.length > 0
                label: qsTr("Open the account page again")
                onClicked: Qt.openUrlExternally(matrix.identityReset.approvalUrl)
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: matrix.identityReset.busy
                label: qsTr("Stop")
                onClicked: matrix.identityReset.cancel()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: page.message.length > 0
                font.pixelSize: Theme.fontSizeSmall
                color: page.messageIsError ? Theme.errorColor : Theme.highlightColor
                text: page.message
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.finished
                label: qsTr("Set up the key backup")
                onClicked: pageStack.push(Qt.resolvedUrl("EncryptionPage.qml"))
            }
        }

        VerticalScrollDecorator { }
    }
}
