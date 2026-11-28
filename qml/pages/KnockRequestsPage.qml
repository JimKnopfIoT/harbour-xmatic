import QtQuick 2.0
import Sailfish.Silica 1.0

// Open requests to join. Accept sends an invitation, decline removes the
// request; the core checks that the request is still open before either.
Page {
    id: page

    property string roomId
    property string roomName
    property string message: ""

    allowedOrientations: Orientation.All

    readonly property var can: matrix.roomAdmin.info.roomId === roomId ? matrix.roomAdmin.info.can : ({})

    Component.onCompleted: {
        if (matrix.roomAdmin.info.roomId !== roomId) {
            matrix.roomAdmin.load(roomId)
        }
        matrix.roomAdmin.loadKnocks(roomId)
    }

    Connections {
        target: matrix.roomAdmin
        onFailed: page.message = message
        onChanged: page.message = ""
    }

    SilicaListView {
        id: list

        anchors.fill: parent
        currentIndex: -1
        model: matrix.roomAdmin.knocks

        header: Column {
            width: list.width

            PageHeader {
                title: qsTr("Requests to join")
                description: page.roomName
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                visible: page.message.length > 0
                text: page.message
            }
        }

        PullDownMenu {
            busy: matrix.roomAdmin.busy

            MenuItem {
                text: qsTr("Reload")
                onClicked: matrix.roomAdmin.loadKnocks(page.roomId)
            }
        }

        delegate: ListItem {
            id: row

            readonly property var knock: modelData

            contentHeight: texts.height + 2 * Theme.paddingMedium
            menu: rowMenu
            onClicked: openMenu()

            Column {
                id: texts

                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                anchors.verticalCenter: parent.verticalCenter

                Label {
                    width: parent.width
                    truncationMode: TruncationMode.Fade
                    textFormat: Text.PlainText
                    color: row.highlighted ? Theme.highlightColor : Theme.primaryColor
                    text: row.knock.name || row.knock.userId
                }

                Label {
                    width: parent.width
                    truncationMode: TruncationMode.Fade
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.fontSizeExtraSmall
                    color: Theme.secondaryColor
                    text: row.knock.userId
                }

                Label {
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    visible: text.length > 0
                    font.pixelSize: Theme.fontSizeExtraSmall
                    color: Theme.secondaryHighlightColor
                    text: row.knock.reason || ""
                }
            }

            Component {
                id: rowMenu

                ContextMenu {
                    MenuItem {
                        text: qsTr("Accept")
                        enabled: page.can.invite === true
                        onClicked: matrix.roomAdmin.answerKnock(page.roomId, row.knock.userId, true)
                    }
                    MenuItem {
                        text: qsTr("Decline")
                        enabled: page.can.kick === true
                        onClicked: row.remorseAction(qsTr("Declining"), function() {
                            if (page.status !== PageStatus.Active || !Qt.application.active) {
                                return
                            }
                            matrix.roomAdmin.answerKnock(page.roomId, row.knock.userId, false)
                        })
                    }
                }
            }
        }

        ViewPlaceholder {
            enabled: list.count === 0 && !matrix.roomAdmin.busy
            text: qsTr("No open requests")
        }

        VerticalScrollDecorator { }
    }
}
