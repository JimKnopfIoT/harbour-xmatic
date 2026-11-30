import QtQuick 2.0
import Sailfish.Silica 1.0

import "SecurityStatus.js" as SecurityStatus

// The room list. Ordering, filtering and unread counts all come from the sync
// service in the core; this view only renders what the model was told.
Page {
    id: page

    // Set when this is the start page: it then attaches the space overview so a
    // sideways swipe reaches it, instead of going through the menu.
    property bool isHome: false

    // Leaving the foreground aborts a running countdown at once: suppressing it
    // at expiry left it firing on return from a minimised app.
    property var activeRemorse: null
    readonly property bool appForeground: Qt.application.active
    onAppForegroundChanged: {
        if (!appForeground && activeRemorse && activeRemorse.pending) {
            activeRemorse.cancel()
        }
    }


    allowedOrientations: Orientation.All

    Component.onCompleted: matrix.startRoomList()

    onStatusChanged: {
        // Silica keeps the field's focus when another page takes it first; the
        // page scope then hands it back, keyboard included. Return to an empty search.
        if ((status === PageStatus.Deactivating || status === PageStatus.Activating)
                && roomList.headerItem) {
            var search = roomList.headerItem.search
            search.focus = false
            if (search.text !== "") {
                search.text = ""
            }
        }
        // Re-attach on every activation: opening a room replaces the attached
        // page, so it has to be restored when coming back.
        if (status === PageStatus.Active && isHome && !pageStack.nextPage(page)) {
            pageStack.pushAttached(Qt.resolvedUrl("SpacesPage.qml"), { isHome: false })
        }
    }

    // The remorse hangs on the page, not the row: a delegate destroyed by a
    // re-sort would execute it. And leaving the page counts as abort, not confirm.
    function confirmLeave(roomId, roomName, invited) {
        var dialog = pageStack.push(
                    Qt.resolvedUrl("ConfirmDialog.qml"),
                    {
                        question: invited ? qsTr("Really decline this invitation?")
                                          : qsTr("Really leave this room?"),
                        subject: roomName,
                        explanation: invited
                                     ? qsTr("The invitation is gone afterwards. You can only get back in if somebody invites you again.")
                                     : qsTr("The room is left and forgotten. It disappears from the chat list, and getting back in needs a new invitation or a public address."),
                        acceptLabel: invited ? qsTr("Decline") : qsTr("Leave")
                    })
        dialog.accepted.connect(function() {
            page.activeRemorse = Remorse.popupAction(page,
                                invited ? qsTr("Declining") : qsTr("Leaving room"),
                                function() {
                                    if (page.status !== PageStatus.Active || !Qt.application.active) {
                                        return
                                    }
                                    matrix.leaveRoom(roomId)
                                })
        })
    }

    SilicaListView {
        id: roomList

        // No current item, ever: Qt Quick auto-selects row 0 and refocuses it on
        // every model reset, which took the keyboard from the search field per keystroke.
        currentIndex: -1

        anchors.fill: parent
        model: matrix.rooms

        // The list holds one page and grows only when asked, so reaching the end is
        // the moment. Asking again once everything is loaded costs nothing.
        onAtYEndChanged: {
            if (atYEnd && count > 0) {
                matrix.loadMoreRooms()
            }
        }

        header: Column {
            property alias search: searchField

            width: roomList.width

            PageHeader {
                title: qsTr("Rooms")
                // The core reconnects on its own; this only says so. A server that cannot do
                // this app's sync produces the same "offline", and waiting will not help.
                description: {
                    if (!matrix.serverSupported) {
                        return qsTr("This homeserver is not supported")
                    }
                    // Not "offline": waiting does not end this one, and the sync is
                    // stopped on purpose rather than trying again.
                    if (matrix.storageDamaged) {
                        return qsTr("Local data damaged")
                    }
                    // Only while the sync window grows or the core holds a page back: the
                    // server's count includes spaces and invitations the list never shows.
                    var growing = matrix.roomTotal < 0
                            || matrix.knownRoomTotal < matrix.roomTotal
                            || matrix.roomListHasMore
                    var counted = searchField.text.length > 0 || !growing
                            ? ""
                            : qsTr("%1 of %2 rooms").arg(roomList.count)
                                    .arg(matrix.roomTotal >= 0
                                         ? matrix.roomTotal : "?")
                    if (matrix.syncState === "offline") {
                        var offline = qsTr("Offline — waiting for the network")
                        return counted.length > 0 ? offline + " · " + counted
                                                  : offline
                    }
                    return counted
                }

                // The device's security where the user actually is. Gone while everything is
                // green: an indicator that is always lit says nothing.
                MouseArea {
                    anchors.left: parent.left
                    anchors.leftMargin: Theme.horizontalPageMargin
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.itemSizeExtraSmall
                    height: width
                    visible: SecurityStatus.needsAttention(matrix)
                    onClicked: pageStack.push(Qt.resolvedUrl("SecurityStatusPage.qml"))

                    SecurityLamp {
                        anchors.centerIn: parent
                        overall: true
                    }
                }
            }

            // Only when the server itself is the problem: the empty list needs
            // a reason, or it reads as a network hiccup that never clears.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.errorColor
                visible: !matrix.serverSupported
                text: qsTr("Your homeserver does not offer the sync this app needs (simplified sliding sync, MSC4186). Rooms cannot be loaded from it. A newer server version, or an account on a server that supports it, is required.")
            }

            // The repair runs by itself and clears this line; what is left here is
            // the case where it could not, and then the list stays where it is.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.errorColor
                visible: matrix.storageDamaged
                text: qsTr("Part of the data stored on this device cannot be read any more, and xmatic has not been able to put it right while running — so it has stopped syncing rather than meet the same row again. Rebuilding the room data fetches rooms and messages again and keeps this device's keys. If that does not help, signing out and in rebuilds everything — but it replaces this device's keys, so check on the encryption page that the key backup is on before you do.")
            }

            Button {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: matrix.storageDamaged
                text: qsTr("Rebuild room data")
                onClicked: matrix.rebuildLocalData()
            }

            // Server advertises MSC4186 but serves part of the account through it. Joined
            // against joined, once the window is complete; margin of two for a join between.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.highlightColor
                visible: matrix.roomTotal >= 0
                         && matrix.knownRoomTotal >= matrix.roomTotal
                         && matrix.syncedJoinedTotal >= 0
                         && matrix.joinedRoomTotal > matrix.syncedJoinedTotal + 2
                text: qsTr("This server delivers only %1 of your %2 rooms over sliding sync, the sync this app needs. The missing ones — often bridged chats — cannot be shown here; apps using the classic sync still see them.")
                      .arg(matrix.syncedJoinedTotal).arg(matrix.joinedRoomTotal)
            }

            SearchField {
                id: searchField

                width: parent.width
                placeholderText: qsTr("Search rooms")
                // The keyboard's word list is a store outside this sandbox and suggests what
                // it learned in other apps. Same hints as the password line.
                inputMethodHints: Qt.ImhNoPredictiveText
                                  | Qt.ImhSensitiveData
                                  | Qt.ImhNoAutoUppercase
                onTextChanged: matrix.setRoomFilter(text)
            }
        }

        delegate: RoomDelegate {
            id: roomEntry

            // The one list where rooms from different spaces stand next to each
            // other, so the one list where the letter says something.
            showSpaceMarker: true

            onClicked: pageStack.push(Qt.resolvedUrl("RoomPage.qml"), {
                                          roomId: model.id,
                                          roomName: model.name,
                                          invited: model.membership === "invited",
                                          encrypted: model.encrypted
                                      })

            menu: ContextMenu {
                MenuItem {
                    // One entry for both ways: the menu holds no more in landscape.
                    // Read without opening it, unread as a reminder on every client.
                    readonly property bool unread: model.unread > 0 || model.mentions > 0
                                                   || model.markedUnread === true
                                                   || model.uncounted === true
                    text: unread ? qsTr("Mark as read") : qsTr("Mark as unread")
                    visible: model.membership === "joined"
                    onClicked: unread ? matrix.markRoomRead(model.id)
                                      : matrix.markRoomUnread(model.id)
                }

                MenuItem {
                    text: model.favourite
                          ? qsTr("Remove from favourites") : qsTr("Favourite")
                    visible: model.membership !== "invited"
                    onClicked: matrix.setRoomFavourite(model.id, !model.favourite)
                }

                MenuItem {
                    // Low priority sinks the room to the bottom and silences its
                    // notifications.
                    text: model.lowPriority
                          ? qsTr("Normal priority") : qsTr("Low priority")
                    visible: model.membership !== "invited"
                    onClicked: matrix.setRoomLowPriority(model.id, !model.lowPriority)
                }

                MenuItem {
                    // The change syncs into the account's push rules, so it
                    // holds on every client, not only here.
                    text: model.muted ? qsTr("Unmute") : qsTr("Mute")
                    visible: model.membership !== "invited"
                    onClicked: matrix.setRoomMuted(model.id, !model.muted)
                }

                MenuItem {
                    // On an invitation this declines it, so the entry says so. Read here, before
                    // anything asynchronous: the model may have moved on by then.
                    text: model.membership === "invited"
                          ? qsTr("Decline invitation") : qsTr("Leave room")
                    onClicked: page.confirmLeave(model.id, model.name,
                                                 model.membership === "invited")
                }

                MenuItem {
                    text: qsTr("Report and decline")
                    visible: model.membership === "invited"
                    onClicked: pageStack.push(Qt.resolvedUrl("ReportDialog.qml"),
                                              { kind: "invite", roomId: model.id, subject: model.name })
                }
            }
        }

        ViewPlaceholder {
            enabled: roomList.count === 0
            text: qsTr("No rooms")
            hintText: qsTr("Rooms you join show up here once the first sync is through.")
        }

        PullDownMenu {
            MenuItem {
                text: qsTr("About xmatic")
                onClicked: pageStack.push(Qt.resolvedUrl("AboutPage.qml"))
            }

            MenuItem {
                text: qsTr("Verify user")
                onClicked: pageStack.push(Qt.resolvedUrl("VerifyUserPage.qml"))
            }

            // The four ways into a room are one entry: a menu holds about five before the
            // last is out of reach, and these are all "start something".
            MenuItem {
                text: qsTr("Rooms")
                onClicked: pageStack.push(Qt.resolvedUrl("RoomActionsPage.qml"))
            }


            MenuItem {
                text: qsTr("Account")
                onClicked: pageStack.push(Qt.resolvedUrl("AccountPage.qml"))
            }

        }

        VerticalScrollDecorator { }
    }
}
