import QtQuick 2.0
import Sailfish.Silica 1.0

// Names the device before it is signed out. A password account confirms with
// the password, which leaves the field as it is sent; an OAuth one goes to its page.
Dialog {
    id: dialog

    property string deviceId
    property string deviceName
    property bool oauth: false

    allowedOrientations: Orientation.All
    canAccept: oauth || passwordField.text.length > 0

    onAccepted: {
        var password = oauth ? "" : passwordField.text
        passwordField.text = ""
        matrix.devices.remove(dialog.deviceId, password)
        password = ""
    }
    onRejected: passwordField.text = ""
    Component.onDestruction: passwordField.text = ""

    readonly property bool appForeground: Qt.application.active
    onAppForegroundChanged: if (!appForeground) passwordField.text = ""

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column

            width: parent.width
            spacing: Theme.paddingLarge

            DialogHeader {
                acceptText: dialog.oauth ? qsTr("Continue") : qsTr("Sign out")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeLarge
                color: Theme.highlightColor
                textFormat: Text.PlainText
                text: dialog.deviceName
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.secondaryHighlightColor
                textFormat: Text.PlainText
                text: dialog.deviceId
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.highlightColor
                text: dialog.oauth
                      ? qsTr("Your account is managed on your server's account page. It opens in the browser with this device selected; sign it out there.")
                      : qsTr("The device is signed out and loses access to your encrypted messages. Whoever uses it has to sign in again.")
            }

            PasswordField {
                id: passwordField

                width: parent.width
                visible: !dialog.oauth
                showEchoModeToggle: false
                label: qsTr("Your password")
                placeholderText: qsTr("Your password")
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData | Qt.ImhNoAutoUppercase
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.enabled: dialog.canAccept
                EnterKey.onClicked: dialog.accept()
            }
        }

        VerticalScrollDecorator { }
    }
}
