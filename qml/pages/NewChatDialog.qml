import QtQuick 2.0
import Sailfish.Silica 1.0

// Start a conversation by Matrix ID. An existing private room with exactly
// that person is reused - two would split the conversation.
Dialog {
    id: dialog

    allowedOrientations: Orientation.All

    /// Filled in when a tapped link brought the user here.
    property string prefill: ""
    /// The message with the invitation, handed over by `/invite`.
    property string message: ""
    /// The core refuses more.
    readonly property bool tooLong: messageField.text.trim().length > 500

    canAccept: userField.text.trim().length > 3 && !dialog.tooLong
               && !matrix.startingDirectChat

    onAccepted: {
        Qt.inputMethod.commit()
        matrix.startDirectChat(userField.text, messageField.text)
    }

    // The last attempt failed: nothing has to be typed again.
    Component.onCompleted: {
        if (prefill.length === 0 && app.unsentInvitation) {
            userField.text = app.unsentInvitation.userId
            messageField.text = app.unsentInvitation.message
            app.unsentInvitation = null
        }
    }

    // In landscape the dialog is barely taller than its header, so the field has
    // to be reachable by scrolling.
    SilicaFlickable {
        anchors.fill: parent
        contentHeight: content.height

        VerticalScrollDecorator {}

        Column {
            id: content

            width: parent.width
            spacing: Theme.paddingMedium

            DialogHeader {
                acceptText: qsTr("Start chat")
            }

            TextField {
                id: userField

                width: parent.width
                text: dialog.prefill
                label: qsTr("User ID")
                placeholderText: "@name:server"
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                focus: true
                EnterKey.iconSource: "image://theme/icon-m-enter-next"
                EnterKey.onClicked: messageField.focus = true
            }

            TextArea {
                id: messageField

                width: parent.width
                text: dialog.message
                label: qsTr("Message with the invitation")
                placeholderText: qsTr("Message with the invitation (optional)")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                visible: messageField.text.length > 0
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: dialog.tooLong ? Theme.errorColor : Theme.secondaryColor
                text: dialog.tooLong
                      ? qsTr("The message with the invitation is too long.")
                      : qsTr("The message with an invitation is not encrypted. The servers involved can read it.")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("The other side receives an invitation and the chat appears in your list right away. Messages are encrypted from the start.")
            }
        }
    }
}
