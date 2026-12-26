import QtQuick 2.0
import Sailfish.Silica 1.0

// Who sent the invitation. The address is the part nobody can choose freely,
// so it is wrapped, never cut.
Column {
    id: block

    property string roomId
    property var inviter: null
    property var rooms: []
    property bool asking: true
    property bool complete: false

    width: parent ? parent.width : 0
    spacing: Theme.paddingMedium

    Component.onCompleted: matrix.invitations.load(roomId)

    Connections {
        target: matrix.invitations
        onDetails: if (roomId === block.roomId) block.inviter = inviter
        onSharedRooms: {
            if (roomId === block.roomId) {
                block.rooms = names
                block.complete = complete
                block.asking = false
            }
        }
    }

    SectionHeader {
        text: qsTr("Invited by")
        visible: block.inviter !== null
    }

    Label {
        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        visible: text.length > 0
        text: block.inviter ? block.inviter.displayName : ""
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        maximumLineCount: 3
        elide: Text.ElideRight
        color: Theme.highlightColor
    }

    BackgroundItem {
        width: parent.width
        height: addressLabel.height + 2 * Theme.paddingMedium
        visible: block.inviter !== null
        onClicked: {
            Clipboard.text = block.inviter.userId
            copiedHint.opacity = 1.0
            copiedTimer.restart()
        }

        Label {
            id: addressLabel

            x: Theme.horizontalPageMargin
            width: parent.width - 2 * Theme.horizontalPageMargin
            anchors.verticalCenter: parent.verticalCenter
            text: block.inviter ? block.inviter.userId : ""
            textFormat: Text.PlainText
            wrapMode: Text.WrapAnywhere
            color: parent.highlighted ? Theme.highlightColor : Theme.primaryColor
        }
    }

    Label {
        id: copiedHint

        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        font.pixelSize: Theme.fontSizeExtraSmall
        color: Theme.secondaryHighlightColor
        text: qsTr("Address copied")
        opacity: 0.0
        visible: opacity > 0
        Behavior on opacity { FadeAnimation { } }

        Timer {
            id: copiedTimer
            interval: 2000
            onTriggered: copiedHint.opacity = 0.0
        }
    }

    Label {
        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        visible: block.inviter !== null
        text: qsTr("Anyone can choose any display name. Only the address shows who it is.")
        wrapMode: Text.Wrap
        font.pixelSize: Theme.fontSizeExtraSmall
        color: Theme.secondaryColor
    }

    SectionHeader {
        text: qsTr("Message with the invitation")
        visible: reasonLabel.visible
    }

    Label {
        id: reasonLabel

        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        visible: text.length > 0
        text: block.inviter ? block.inviter.reason : ""
        // Plain: a stranger's link is not to be tapped here.
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        font.pixelSize: Theme.fontSizeSmall
    }

    SectionHeader {
        text: qsTr("Shared rooms")
        visible: block.inviter !== null
    }

    BusyIndicator {
        x: Theme.horizontalPageMargin
        size: BusyIndicatorSize.Small
        running: block.asking && block.inviter !== null
        visible: running
    }

    Label {
        x: Theme.horizontalPageMargin
        width: parent.width - 2 * Theme.horizontalPageMargin
        visible: !block.asking && block.inviter !== null
        // None is said only where the server confirmed it.
        text: block.rooms.length > 0
              ? block.rooms.join("\n")
              : block.complete ? qsTr("No rooms in common")
                               : qsTr("No rooms in common are known")
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        font.pixelSize: Theme.fontSizeSmall
        color: block.rooms.length > 0 ? Theme.primaryColor : Theme.secondaryColor
    }
}
