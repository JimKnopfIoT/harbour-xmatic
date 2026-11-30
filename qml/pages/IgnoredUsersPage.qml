import QtQuick 2.0
import Sailfish.Silica 1.0

// The account's ignored users. The list lives on the homeserver, so it holds in
// every client; tapping a row stops ignoring, behind a remorse.
Page {
    id: page

    property var users: []
    // Unknown is not empty: "nobody is ignored" only after the server answered.
    property bool listLoaded: false
    property bool listFailed: false

    function reload() {
        page.listFailed = false
        page.serverError = ""
        matrix.loadIgnoredUsers()
        matrix.inviteBlock.load()
        matrix.blockedServers.load()
    }

    property string serverError: ""

    // Remorse guard as elsewhere: abort on minimise, never fire on an
    // inactive page.
    property var activeRemorse: null
    readonly property bool appForeground: Qt.application.active
    onAppForegroundChanged: {
        if (!appForeground && activeRemorse && activeRemorse.pending) {
            activeRemorse.cancel()
        }
    }

    allowedOrientations: Orientation.All

    Component.onCompleted: page.reload()

    property string blockError: ""

    Connections {
        target: matrix.inviteBlock
        onFailed: page.blockError = message
    }

    Connections {
        target: matrix.blockedServers
        onFailed: page.serverError = message
    }

    // Declines what waits from that server at once, and the inviters see it: asked first.
    function confirmBlock(entry) {
        var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
                                        question: qsTr("Block this server?"),
                                        subject: entry,
                                        explanation: qsTr("Invitations from it, and from every server below it, are declined from now on - the ones waiting too."),
                                        acceptLabel: qsTr("Block")
                                    })
        dialog.accepted.connect(function() {
            page.serverError = ""
            matrix.blockedServers.add(entry)
        })
    }

    Connections {
        target: matrix
        onIgnoredUsersReady: {
            page.users = users
            page.listLoaded = true
            page.listFailed = false
        }
        // An unignore elsewhere (a profile page) changes this list too.
        onMemberChanged: matrix.loadIgnoredUsers()
        // The load clears the error first, so one arriving before the list is its failure.
        onLastErrorChanged: {
            if (!page.listLoaded && matrix.lastError.length > 0) {
                page.listFailed = true
            }
        }
    }

    SilicaListView {
        id: listView

        anchors.fill: parent
        model: page.users

        header: Column {
            width: listView.width

            PageHeader {
                title: qsTr("Ignored users")
            }

            // Unknown is not "off": the switch then asks again instead of writing.
            TextSwitch {
                readonly property var supported: matrix.inviteBlock.supported
                readonly property var blocked: matrix.inviteBlock.blocked
                readonly property bool unknown: supported === true ? (blocked !== true && blocked !== false)
                                                                   : supported !== false

                automaticCheck: false
                checked: matrix.inviteBlock.blocked === true
                busy: matrix.inviteBlock.busy
                enabled: supported !== false && !matrix.inviteBlock.busy
                text: qsTr("Block all invitations")
                description: supported === false
                             ? qsTr("Your homeserver does not support this setting.")
                             : unknown && !matrix.inviteBlock.busy
                               ? qsTr("Your homeserver could not be asked. Tap to try again.")
                               : qsTr("Your homeserver refuses every invitation to your account, in every client. Rooms you are in stay as they are, and you can still join public rooms.")
                onClicked: {
                    page.blockError = ""
                    if (unknown) {
                        matrix.inviteBlock.load()
                    } else {
                        matrix.inviteBlock.setBlocked(!checked)
                    }
                }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                visible: page.blockError.length > 0
                text: page.blockError
            }

            SectionHeader {
                text: qsTr("Blocked servers")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: matrix.blockedServers.serverSide === true
                      ? qsTr("Invitations from these servers, and from every server below them, are refused by your homeserver, in every client. xmatic declines any that still arrive.")
                      : qsTr("xmatic declines invitations from these servers, and from every server below them, as they arrive and while it runs. Other apps show them until then. The person who invited you sees the decline.")
            }

            // Unknown is not empty: adding onto it would drop the stored list.
            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                visible: matrix.blockedServers.servers === undefined && !matrix.blockedServers.busy
                text: qsTr("The list could not be loaded. Pull down to try again.")
            }

            Repeater {
                model: matrix.blockedServers.servers !== undefined ? matrix.blockedServers.servers : []

                ListItem {
                    id: serverRow

                    width: parent.width
                    contentHeight: Theme.itemSizeSmall
                    enabled: !matrix.blockedServers.busy
                    onClicked: {
                        var server = modelData
                        page.activeRemorse = Remorse.popupAction(
                                    page, qsTr("No longer blocking"), function() {
                                        page.activeRemorse = null
                                        if (page.status !== PageStatus.Active
                                                || !Qt.application.active) {
                                            return
                                        }
                                        matrix.blockedServers.remove(server)
                                    })
                    }

                    Label {
                        anchors {
                            left: parent.left
                            leftMargin: Theme.horizontalPageMargin
                            right: parent.right
                            rightMargin: Theme.horizontalPageMargin
                            verticalCenter: parent.verticalCenter
                        }
                        truncationMode: TruncationMode.Fade
                        color: serverRow.highlighted ? Theme.highlightColor : Theme.primaryColor
                        textFormat: Text.PlainText
                        text: modelData
                    }
                }
            }

            TextField {
                id: serverField

                // Emptied only once it went through: a refused entry stays to be corrected.
                Connections {
                    target: matrix.blockedServers
                    onSaved: serverField.text = ""
                }

                width: parent.width
                enabled: matrix.blockedServers.servers !== undefined && !matrix.blockedServers.busy
                label: qsTr("Block a server")
                placeholderText: qsTr("Block a server")
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText | Qt.ImhUrlCharactersOnly
                EnterKey.enabled: text.trim().length > 0
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.onClicked: {
                    Qt.inputMethod.commit()
                    page.confirmBlock(text.trim())
                }
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                visible: page.serverError.length > 0
                text: page.serverError
            }

            SectionHeader {
                text: qsTr("Ignored users")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("The list belongs to your account: the server stops delivering these people's messages, in every client. Tap somebody to stop ignoring them.")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                textFormat: Text.PlainText
                visible: page.listFailed || (page.listLoaded && matrix.lastError.length > 0)
                text: page.listFailed ? qsTr("The list could not be loaded. Pull down to try again.")
                                      : matrix.lastError
            }

            // In the header, not a placeholder: centred in the view, it lay over the switch.
            Item {
                width: 1
                height: Theme.paddingLarge
                visible: page.listLoaded && listView.count === 0
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeLarge
                color: Theme.highlightColor
                visible: page.listLoaded && listView.count === 0
                text: qsTr("Nobody is ignored")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                color: Theme.secondaryHighlightColor
                visible: page.listLoaded && listView.count === 0
                text: qsTr("You can ignore somebody from their profile.")
            }
        }

        PullDownMenu {
            MenuItem {
                text: qsTranslate("MemberProfilePage", "Reload")
                onClicked: page.reload()
            }
        }

        delegate: ListItem {
            id: row

            contentHeight: Theme.itemSizeSmall

            onClicked: {
                var userId = modelData
                page.activeRemorse = Remorse.popupAction(
                            page, qsTr("No longer ignoring"), function() {
                                page.activeRemorse = null
                                if (page.status !== PageStatus.Active
                                        || !Qt.application.active) {
                                    return
                                }
                                matrix.setMemberIgnored(userId, false)
                            })
            }

            Label {
                anchors {
                    left: parent.left
                    leftMargin: Theme.horizontalPageMargin
                    right: parent.right
                    rightMargin: Theme.horizontalPageMargin
                    verticalCenter: parent.verticalCenter
                }
                truncationMode: TruncationMode.Fade
                color: row.highlighted ? Theme.highlightColor : Theme.primaryColor
                textFormat: Text.PlainText
                text: modelData
            }
        }


        VerticalScrollDecorator { }
    }
}
