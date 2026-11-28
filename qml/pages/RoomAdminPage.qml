import QtQuick 2.0
import Sailfish.Silica 1.0

// Who may join, who reads the history, the room's addresses, server access and
// the upgrade (src/roomadminactions.cpp). Each entry is read-only where the
// room's levels do not allow the change, or where the server could not be asked.
Page {
    id: page

    property string roomId
    property string roomName
    property string message: ""
    property bool messageIsError: false

    readonly property var info: matrix.roomAdmin.info
    readonly property bool loaded: info.roomId === roomId
    readonly property var can: loaded ? info.can : ({})
    readonly property var supports: loaded ? info.supports : ({})
    readonly property string joinRule: loaded && info.joinRules ? (info.joinRules.join_rule || "invite") : ""
    readonly property var allowSpaces: {
        var allow = loaded && info.joinRules && info.joinRules.allow ? info.joinRules.allow : []
        var ids = []
        for (var i = 0; i < allow.length; ++i) {
            if (allow[i].room_id) {
                ids.push(allow[i].room_id)
            }
        }
        return ids
    }
    readonly property string history: loaded && info.history ? (info.history.history_visibility || "shared") : ""
    readonly property string canonical: loaded && info.aliases ? (info.aliases.alias || "") : ""
    readonly property var altAliases: loaded && info.aliases && info.aliases.alt_aliases ? info.aliases.alt_aliases : []
    readonly property var allAliases: {
        var list = []
        if (canonical.length > 0) {
            list.push(canonical)
        }
        for (var i = 0; i < altAliases.length; ++i) {
            if (altAliases[i] !== canonical) {
                list.push(altAliases[i])
            }
        }
        return list
    }

    allowedOrientations: Orientation.All

    Component.onCompleted: matrix.roomAdmin.load(roomId)

    function say(text, isError) {
        page.message = text
        page.messageIsError = isError
    }

    Connections {
        target: matrix.roomAdmin
        onFailed: page.say(message, true)
        onChanged: page.say(qsTr("Saved"), false)
        onUpgraded: page.say(qsTr("The room was upgraded. The old room now points to the new one, and its members are asked to follow."), false)
    }

    function ruleName(rule) {
        switch (rule) {
        case "invite": return qsTr("Invited people only")
        case "knock": return qsTr("Anyone may ask to join")
        case "public": return qsTr("Anyone may join")
        case "restricted": return qsTr("Members of the space")
        case "knock_restricted": return qsTr("Members of the space, others may ask")
        }
        return qsTr("Unknown")
    }

    function historyName(value) {
        switch (value) {
        case "shared": return qsTr("Members, also from before they joined")
        case "invited": return qsTr("Members, from their invitation on")
        case "joined": return qsTr("Members, from their joining on")
        case "world_readable": return qsTr("Anyone, also without joining")
        }
        return qsTr("Unknown")
    }

    function chooseRule(rule) {
        if (rule === page.joinRule) {
            return
        }
        var spaces = (rule === "restricted" || rule === "knock_restricted") ? page.allowSpaces : []
        if (rule === "public") {
            var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
                question: qsTr("Let anyone join?"),
                subject: page.roomName,
                explanation: qsTr("Anyone who knows the address can join and read what is written from then on, without asking."),
                acceptLabel: qsTr("Allow")
            })
            dialog.accepted.connect(function() { matrix.roomAdmin.setJoinRule(page.roomId, rule, spaces) })
            return
        }
        matrix.roomAdmin.setJoinRule(page.roomId, rule, spaces)
    }

    function chooseHistory(value) {
        if (value === page.history) {
            return
        }
        if (value === "world_readable") {
            var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
                question: qsTr("Make the history readable for anyone?"),
                subject: page.roomName,
                explanation: qsTr("Anyone can read new messages without joining, also from outside your server. In an encrypted room only members can decrypt them."),
                acceptLabel: qsTr("Make readable")
            })
            dialog.accepted.connect(function() { matrix.roomAdmin.setHistory(page.roomId, value) })
            return
        }
        matrix.roomAdmin.setHistory(page.roomId, value)
    }

    function confirmUpgrade(version) {
        var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
            question: qsTr("Upgrade this room?"),
            subject: page.roomName,
            explanation: qsTr("A new room of version %1 replaces this one. Everybody has to move over, the old room stays as an archive, and this cannot be undone.").arg(version),
            acceptLabel: qsTr("Upgrade")
        })
        dialog.accepted.connect(function() { matrix.roomAdmin.upgrade(page.roomId, version) })
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        PullDownMenu {
            busy: matrix.roomAdmin.busy

            MenuItem {
                text: qsTr("Requests to join")
                visible: page.can.invite === true || page.can.kick === true
                onClicked: pageStack.push(Qt.resolvedUrl("KnockRequestsPage.qml"),
                                          { roomId: page.roomId, roomName: page.roomName })
            }
            MenuItem {
                text: qsTr("Server access")
                onClicked: pageStack.push(Qt.resolvedUrl("ServerAclPage.qml"),
                                          { roomId: page.roomId, roomName: page.roomName })
            }
            MenuItem {
                text: qsTr("Reload")
                onClicked: matrix.roomAdmin.load(page.roomId)
            }
        }

        Column {
            id: column

            width: page.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Joining and history")
                description: page.roomName
            }

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                size: BusyIndicatorSize.Medium
                running: !page.loaded
                visible: running
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeSmall
                color: page.messageIsError ? Theme.errorColor : Theme.highlightColor
                visible: page.message.length > 0
                text: page.message
            }

            SectionHeader {
                text: qsTr("Who may join")
                visible: page.loaded
            }

            // A row with a menu, not a ComboBox: its value is the server's, never the last tap.
            ListItem {
                id: ruleRow

                visible: page.loaded
                enabled: page.can.joinRules === true && !matrix.roomAdmin.busy
                contentHeight: ruleTexts.height + 2 * Theme.paddingMedium
                menu: ruleMenu
                onClicked: openMenu()

                Column {
                    id: ruleTexts

                    x: Theme.horizontalPageMargin
                    width: parent.width - 2 * Theme.horizontalPageMargin
                    anchors.verticalCenter: parent.verticalCenter

                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        color: ruleRow.highlighted ? Theme.highlightColor : Theme.primaryColor
                        text: page.ruleName(page.joinRule)
                    }
                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        font.pixelSize: Theme.fontSizeExtraSmall
                        color: Theme.secondaryColor
                        text: page.can.joinRules === true
                              ? qsTr("Tap to change")
                              : qsTr("Read only: your role does not allow a change, or the server could not be asked.")
                    }
                }

                Component {
                    id: ruleMenu

                    ContextMenu {
                        MenuItem { text: page.ruleName("invite"); onClicked: page.chooseRule("invite") }
                        MenuItem {
                            text: page.ruleName("knock")
                            visible: page.supports.knock === true
                            onClicked: page.chooseRule("knock")
                        }
                        MenuItem {
                            text: page.ruleName("restricted")
                            visible: page.supports.restricted === true && page.allowSpaces.length > 0
                            onClicked: page.chooseRule("restricted")
                        }
                        MenuItem {
                            text: page.ruleName("knock_restricted")
                            visible: page.supports.knockRestricted === true && page.allowSpaces.length > 0
                            onClicked: page.chooseRule("knock_restricted")
                        }
                        MenuItem { text: page.ruleName("public"); onClicked: page.chooseRule("public") }
                    }
                }
            }

            SectionHeader {
                text: qsTr("Who reads the history")
                visible: page.loaded
            }

            ListItem {
                id: historyRow

                visible: page.loaded
                enabled: page.can.history === true && !matrix.roomAdmin.busy
                contentHeight: historyTexts.height + 2 * Theme.paddingMedium
                menu: historyMenu
                onClicked: openMenu()

                Column {
                    id: historyTexts

                    x: Theme.horizontalPageMargin
                    width: parent.width - 2 * Theme.horizontalPageMargin
                    anchors.verticalCenter: parent.verticalCenter

                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        color: historyRow.highlighted ? Theme.highlightColor : Theme.primaryColor
                        text: page.historyName(page.history)
                    }
                    Label {
                        width: parent.width
                        wrapMode: Text.Wrap
                        font.pixelSize: Theme.fontSizeExtraSmall
                        color: Theme.secondaryColor
                        text: qsTr("Applies to messages from now on. Older ones keep the rule they were written under.")
                    }
                }

                Component {
                    id: historyMenu

                    ContextMenu {
                        MenuItem { text: page.historyName("shared"); onClicked: page.chooseHistory("shared") }
                        MenuItem { text: page.historyName("invited"); onClicked: page.chooseHistory("invited") }
                        MenuItem { text: page.historyName("joined"); onClicked: page.chooseHistory("joined") }
                        MenuItem { text: page.historyName("world_readable"); onClicked: page.chooseHistory("world_readable") }
                    }
                }
            }

            SectionHeader {
                text: qsTr("Addresses")
                visible: page.loaded
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: page.loaded && page.allAliases.length === 0
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("This room has no address. People join it by invitation or through a space.")
            }

            Repeater {
                model: page.loaded ? page.allAliases : []

                ListItem {
                    id: aliasItem

                    width: column.width
                    contentHeight: Theme.itemSizeSmall
                    menu: page.can.aliases === true ? aliasMenu : null

                    Label {
                        x: Theme.horizontalPageMargin
                        width: parent.width - 2 * Theme.horizontalPageMargin
                        anchors.verticalCenter: parent.verticalCenter
                        truncationMode: TruncationMode.Fade
                        textFormat: Text.PlainText
                        color: aliasItem.highlighted ? Theme.highlightColor : Theme.primaryColor
                        text: modelData + (modelData === page.canonical ? "  · " + qsTr("main address") : "")
                    }

                    Component {
                        id: aliasMenu

                        ContextMenu {
                            MenuItem {
                                text: qsTr("Make main address")
                                visible: modelData !== page.canonical
                                onClicked: matrix.roomAdmin.setCanonical(page.roomId, modelData)
                            }
                            MenuItem {
                                text: qsTr("Remove address")
                                onClicked: aliasItem.remorseDelete(function() {
                                    if (page.status !== PageStatus.Active || !Qt.application.active) {
                                        return
                                    }
                                    matrix.roomAdmin.removeAlias(page.roomId, modelData)
                                })
                            }
                        }
                    }
                }
            }

            TextField {
                id: aliasField

                width: parent.width
                visible: page.loaded && page.can.aliases === true
                label: qsTr("New address, ends in :%1").arg(page.loaded ? page.info.server : "")
                placeholderText: qsTr("New address")
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText | Qt.ImhPreferLowercase
                validator: RegExpValidator { regExp: /^#?[A-Za-z0-9._=-]{1,200}$/ }
                EnterKey.enabled: acceptableInput
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.onClicked: {
                    matrix.roomAdmin.addAlias(page.roomId, text)
                    text = ""
                }
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: aliasField.visible
                enabled: aliasField.acceptableInput && !matrix.roomAdmin.busy
                label: qsTr("Add address")
                onClicked: {
                    matrix.roomAdmin.addAlias(page.roomId, aliasField.text)
                    aliasField.text = ""
                }
            }

            SectionHeader {
                text: qsTr("Room version")
                visible: page.loaded
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: page.loaded
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.highlightColor
                text: qsTr("Version %1").arg(page.loaded ? (page.info.version || "?") : "")
            }

            TextField {
                id: versionField

                width: parent.width
                visible: page.loaded && page.can.upgrade === true
                label: qsTr("Upgrade to version")
                placeholderText: qsTr("Upgrade to version")
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                validator: RegExpValidator { regExp: /^[A-Za-z0-9.\-]{1,32}$/ }
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: versionField.visible
                enabled: versionField.acceptableInput && !matrix.roomAdmin.busy
                         && versionField.text !== page.info.version
                label: qsTr("Upgrade room")
                onClicked: page.confirmUpgrade(versionField.text.trim())
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: versionField.visible
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("Only a version your server calls stable is accepted.")
            }
        }

        VerticalScrollDecorator { }
    }
}
