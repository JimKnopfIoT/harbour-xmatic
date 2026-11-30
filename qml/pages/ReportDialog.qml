import QtQuick 2.0
import Sailfish.Silica 1.0

// Every report goes through here: "invite" reports and declines, "event" a
// message, "user" a person. Read by the own server's moderators only.
Dialog {
    id: dialog

    property string kind
    property string roomId
    property string eventId
    property string userId
    // What is reported, as the user knows it: room name, message text, person.
    property string subject

    readonly property string question: kind === "invite" ? qsTr("Report this invitation and decline it?")
                                     : kind === "event" ? qsTr("Report this message?")
                                     : qsTr("Report this person?")
    readonly property string explanation: kind === "invite"
                                          ? qsTr("xmatic also declines the invitation, whether or not the report goes through. The person who invited you sees the decline, not the report.")
                                          : ""
    readonly property string acceptLabel: kind === "invite" ? qsTr("Report and decline") : qsTr("Report")

    allowedOrientations: Orientation.All

    canAccept: kind === "invite" ? roomId.length > 0
             : kind === "event" ? roomId.length > 0 && eventId.length > 0
             : userId.length > 0

    onAccepted: {
        Qt.inputMethod.commit()
        var reason = reasonField.text.trim()
        if (kind === "invite") {
            matrix.reports.reportInvite(roomId, reason)
        } else if (kind === "event") {
            matrix.reports.reportEvent(roomId, eventId, reason)
        } else {
            matrix.reports.reportUser(userId, reason)
        }
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: content.height + Theme.paddingLarge

        VerticalScrollDecorator {}

        Column {
            id: content

            width: parent.width
            spacing: Theme.paddingMedium

            DialogHeader {
                acceptText: dialog.acceptLabel
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.highlightColor
                font.pixelSize: Theme.fontSizeLarge
                textFormat: Text.PlainText
                text: dialog.question
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
                color: Theme.secondaryHighlightColor
                textFormat: Text.PlainText
                visible: dialog.subject.length > 0
                text: dialog.subject
            }

            TextField {
                id: reasonField

                width: parent.width
                label: qsTr("Reason (optional)")
                // The core's bound; past it the whole command would be refused.
                maximumLength: 1000
                placeholderText: qsTr("Reason (optional)")
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.onClicked: dialog.accept()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: dialog.explanation.length > 0
                      ? dialog.explanation + " " + qsTr("The report goes to the moderators of your own homeserver. The reported side is not told.")
                      : qsTr("The report goes to the moderators of your own homeserver. The reported side is not told.")
            }
        }
    }
}
