import QtQuick 2.0
import Sailfish.Silica 1.0

// The members of one room, name over address. A row opens the profile page;
// a long press bans where the power levels allow. The order comes from the core.
Page {
    id: page

    property string roomId
    property string roomName
    property string banError: ""

    allowedOrientations: Orientation.All

    Component.onCompleted: matrix.loadMembers(roomId)

    // Another room's list was open on top: the model holds that one now.
    onStatusChanged: {
        if (status === PageStatus.Active && matrix.membersRoomId !== roomId) {
            matrix.loadMembers(roomId)
        }
    }

    // The same confirmation as the profile page's; the row leaves on the answer.
    function confirmBan(userId, name) {
        var dialog = pageStack.push(
                    Qt.resolvedUrl("ConfirmDialog.qml"),
                    {
                        question: qsTranslate("MemberProfilePage", "Really ban this member?"),
                        subject: name.length > 0 ? name : userId,
                        explanation: (page.roomName.length > 0 ? page.roomName + "\n\n" : "")
                                     + qsTranslate("MemberProfilePage", "%1 is removed from the room and cannot come back until the ban is lifted.").arg(userId),
                        acceptLabel: qsTranslate("MemberProfilePage", "Ban")
                    })
        dialog.accepted.connect(function() {
            page.banError = ""
            matrix.bans.ban(page.roomId, userId, "")
        })
    }

    Connections {
        target: matrix.bans
        onFailed: {
            if (action === "ban" && roomId === page.roomId) {
                page.banError = message
            }
        }
    }

    SilicaListView {
        id: memberList

        anchors.fill: parent
        model: matrix.membersRoomId === page.roomId ? matrix.members : null

        header: Column {
            width: memberList.width

            PageHeader {
                title: qsTr("Members")
                description: page.roomName
            }

            // Loading the list can fail; silence would look empty.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                visible: matrix.lastError.length > 0
                text: matrix.lastError
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                textFormat: Text.PlainText
                visible: page.banError.length > 0
                text: page.banError
            }
        }

        delegate: ListItem {
            id: memberItem

            contentHeight: memberColumn.height + 2 * Theme.paddingMedium
            menu: model.canBan ? banMenu : null

            onClicked: pageStack.push(Qt.resolvedUrl("MemberProfilePage.qml"),
                                      { roomId: page.roomId, userId: model.userId })

            Component {
                id: banMenu

                ContextMenu {
                    MenuItem {
                        text: qsTr("Ban…")
                        onClicked: page.confirmBan(model.userId, model.displayName)
                    }
                }
            }

            Avatar {
                id: memberAvatar

                anchors {
                    left: parent.left
                    leftMargin: Theme.horizontalPageMargin
                    verticalCenter: parent.verticalCenter
                }
                size: Theme.iconSizeMedium
                source: model.avatar || ""
                name: model.displayName
            }

            Column {
                id: memberColumn

                anchors {
                    left: memberAvatar.right
                    leftMargin: Theme.paddingMedium
                    right: parent.right
                    rightMargin: Theme.horizontalPageMargin
                    verticalCenter: parent.verticalCenter
                }
                spacing: Theme.paddingSmall

                Label {
                    width: parent.width
                    truncationMode: TruncationMode.Fade
                    color: memberItem.highlighted ? Theme.highlightColor : Theme.primaryColor
                    textFormat: Text.PlainText
                    text: {
                        var suffix = ""
                        if (model.membership === "invite") {
                            suffix = " · " + qsTr("invited")
                        } else if (model.power >= 100) {
                            suffix = " · " + qsTr("Admin")
                        } else if (model.power >= 50) {
                            suffix = " · " + qsTr("Moderator")
                        }
                        return model.displayName + suffix
                    }
                }

                Label {
                    width: parent.width
                    truncationMode: TruncationMode.Fade
                    font.pixelSize: Theme.fontSizeExtraSmall
                    color: memberItem.highlighted ? Theme.secondaryHighlightColor
                                                  : Theme.secondaryColor
                    textFormat: Text.PlainText
                    text: model.userId
                }
            }

        }

        ViewPlaceholder {
            enabled: memberList.count === 0
            text: qsTr("No members yet")
            hintText: qsTr("The people in this room show up here.")
        }

        VerticalScrollDecorator { }
    }
}
