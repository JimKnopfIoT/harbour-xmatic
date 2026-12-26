import QtQuick 2.0
import Sailfish.Silica 1.0

// Before `/invite` acts: whom it brings in, and what is special about it here.
Dialog {
    id: dialog

    property string userId
    property string message
    property string explanation
    /// In a direct chat a conversation of its own is usually what was meant.
    property bool offerNewChat: false

    signal newChatChosen()

    allowedOrientations: Orientation.All

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        VerticalScrollDecorator {}

        Column {
            id: column

            width: parent.width
            spacing: Theme.paddingLarge

            DialogHeader {
                acceptText: qsTr("Invite")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.WrapAnywhere
                font.pixelSize: Theme.fontSizeLarge
                color: Theme.highlightColor
                textFormat: Text.PlainText
                text: dialog.userId
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.secondaryColor
                font.pixelSize: Theme.fontSizeSmall
                textFormat: Text.PlainText
                text: dialog.explanation
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: dialog.offerNewChat
                label: qsTr("Start a new chat instead")
                onClicked: {
                    dialog.newChatChosen()
                    pageStack.replace(Qt.resolvedUrl("NewChatDialog.qml"),
                                      { prefill: dialog.userId, message: dialog.message })
                }
            }
        }
    }
}
