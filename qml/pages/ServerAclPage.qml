import QtQuick 2.0
import Sailfish.Silica 1.0

// Which servers may take part in the room. The core refuses lists that would
// shut out the own server, because nobody here could undo them afterwards.
Page {
    id: page

    property string roomId
    property string roomName
    property string message: ""
    property bool messageIsError: false
    property bool filled: false

    readonly property var info: matrix.roomAdmin.info
    readonly property bool loaded: info.roomId === roomId
    readonly property var acl: loaded && info.serverAcl ? info.serverAcl : ({})
    readonly property bool unknown: acl.unknown === true
    readonly property bool editable: loaded && info.can.serverAcl === true

    allowedOrientations: Orientation.All

    function fill() {
        if (!page.loaded || page.unknown) {
            return
        }
        allowArea.text = (page.acl.allow || ["*"]).join("\n")
        denyArea.text = (page.acl.deny || []).join("\n")
        ipSwitch.checked = page.acl.allow_ip_literals !== false
        page.filled = true
    }

    Component.onCompleted: {
        if (page.loaded) {
            fill()
        } else {
            matrix.roomAdmin.load(roomId)
        }
    }

    Connections {
        target: matrix.roomAdmin
        onInfoChanged: if (!page.filled) page.fill()
        onFailed: {
            page.message = message
            page.messageIsError = true
        }
        onChanged: {
            if (command === "roomAdmin.setServerAcl") {
                page.message = qsTr("Saved")
                page.messageIsError = false
            }
        }
    }

    function save() {
        var dialog = pageStack.push(Qt.resolvedUrl("ConfirmDialog.qml"), {
            question: qsTr("Change the server access?"),
            subject: page.roomName,
            explanation: qsTr("Servers left out can no longer take part: their users stop receiving messages and cannot write. Your own server is always kept."),
            acceptLabel: qsTr("Change")
        })
        dialog.accepted.connect(function() {
            matrix.roomAdmin.setServerAcl(page.roomId, allowArea.text, denyArea.text, ipSwitch.checked)
        })
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column

            width: page.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Server access")
                description: page.roomName
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("One server per line. * stands for any run of characters, ? for one. A server must be allowed and not denied to take part.")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                visible: page.unknown
                font.pixelSize: Theme.fontSizeSmall
                color: Theme.errorColor
                text: qsTr("The server could not be asked about the current lists, so they cannot be changed now.")
            }

            TextArea {
                id: allowArea

                width: parent.width
                readOnly: !page.editable || page.unknown
                label: qsTr("Allowed servers")
                placeholderText: qsTr("Allowed servers")
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
            }

            TextArea {
                id: denyArea

                width: parent.width
                readOnly: !page.editable || page.unknown
                label: qsTr("Denied servers")
                placeholderText: qsTr("Denied servers")
                inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
            }

            TextSwitch {
                id: ipSwitch

                enabled: page.editable && !page.unknown
                text: qsTr("Allow servers addressed by IP")
                description: qsTr("Servers without a name are a common way around a deny list.")
            }

            WrapButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: page.editable && !page.unknown
                enabled: page.filled && !matrix.roomAdmin.busy
                label: qsTr("Save")
                onClicked: page.save()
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
        }

        VerticalScrollDecorator { }
    }
}
