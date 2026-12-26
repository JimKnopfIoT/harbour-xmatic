import QtQuick 2.0
import Sailfish.Silica 1.0

// Before an invitation to an address nobody has: other spellings of it exist. The
// user picks one, and may still change it.
Dialog {
    id: dialog

    property string typed
    property var suggestions: []
    /// Called with the address to invite.
    property var invite
    /// Called when nothing is to be sent.
    property var dropped

    allowedOrientations: Orientation.All

    canAccept: addressField.text.trim().length > 3

    onAccepted: dialog.invite(addressField.text.trim())
    onRejected: {
        if (dialog.dropped) {
            dialog.dropped()
        }
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        VerticalScrollDecorator {}

        Column {
            id: column

            width: parent.width
            spacing: Theme.paddingLarge

            DialogHeader {
                acceptText: qsTranslate("InviteToRoomDialog", "Invite")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeLarge
                color: Theme.highlightColor
                text: qsTr("Is this the right address?")
            }

            TextField {
                id: addressField

                width: parent.width
                text: dialog.suggestions.length > 0 ? dialog.suggestions[0] : dialog.typed
                label: qsTranslate("InviteToRoomDialog", "User ID")
                placeholderText: "@name:server"
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.onClicked: dialog.accept()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.secondaryColor
                textFormat: Text.PlainText
                text: qsTr("There is no account %1, but one that is spelled differently. Nothing has been sent yet.")
                      .arg(dialog.typed)
            }

            // One suggestion is in the field already.
            Column {
                width: parent.width
                visible: dialog.suggestions.length > 1

                SectionHeader {
                    text: qsTr("These accounts exist")
                }

                Repeater {
                    model: dialog.suggestions.length > 1 ? dialog.suggestions : []

                    BackgroundItem {
                        id: suggestion

                        width: column.width
                        onClicked: addressField.text = modelData

                        Label {
                            x: Theme.horizontalPageMargin
                            width: parent.width - 2 * Theme.horizontalPageMargin
                            anchors.verticalCenter: parent.verticalCenter
                            truncationMode: TruncationMode.Fade
                            color: suggestion.highlighted || addressField.text === modelData
                                   ? Theme.highlightColor : Theme.primaryColor
                            textFormat: Text.PlainText
                            text: modelData
                        }
                    }
                }
            }
        }
    }
}
