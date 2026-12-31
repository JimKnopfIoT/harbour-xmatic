import QtQuick 2.0
import Sailfish.Silica 1.0

// Where something shared from another app lands. Unlike forwarding this ends in
// the room that was picked: the user came from outside and needs to see it sent.
Page {
    id: page

    /// Exactly one of these is set: a link or a piece of text arrives as a
    /// body, a file as a path plus its type.
    property string body: ""
    property string path: ""
    property string mimeType: ""

    allowedOrientations: Orientation.All

    SilicaListView {
        id: roomList

        anchors.fill: parent
        model: matrix.rooms

        header: PageHeader {
            title: qsTr("Send to")
            description: page.body.length > 0 ? page.body : page.path
        }

        delegate: ListItem {
            contentHeight: Theme.itemSizeSmall

            // A room one has only been invited to cannot receive anything yet.
            enabled: model.membership === "joined" && !gate.busy
            opacity: model.membership === "joined" ? 1.0 : 0.4

            onClicked: gate.ask({ id: model.id, name: model.name,
                                  encrypted: model.encrypted })

            Label {
                anchors {
                    left: parent.left
                    leftMargin: Theme.horizontalPageMargin
                    right: parent.right
                    rightMargin: Theme.horizontalPageMargin
                    verticalCenter: parent.verticalCenter
                }
                truncationMode: TruncationMode.Fade
                textFormat: Text.PlainText
                text: model.name
            }
        }

        ViewPlaceholder {
            enabled: roomList.count === 0
            text: qsTr("No rooms")
        }

        VerticalScrollDecorator { }
    }

    RecipientGate {
        id: gate

        page: page
        onPassed: {
            // Fresh from another application, not a picture that has been
            // through the network once: it goes through the same shrinking.
            matrix.forwardToRoom(room.id, page.body, page.path, page.mimeType, false)
            pageStack.replace(Qt.resolvedUrl("RoomPage.qml"), {
                                  roomId: room.id,
                                  roomName: room.name,
                                  encrypted: room.encrypted
                              })
        }
    }
}
