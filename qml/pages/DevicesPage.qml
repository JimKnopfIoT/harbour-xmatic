import QtQuick 2.0
import Sailfish.Silica 1.0

// The account's devices (src/deviceactions.cpp). This one is marked and has no
// sign-out here; every other one is signed out behind a dialog that names it.
Page {
    id: page

    allowedOrientations: Orientation.All

    property string message: ""

    Component.onCompleted: matrix.devices.refresh()

    Connections {
        target: matrix.devices
        onFailed: page.message = message
        onRemoved: page.message = ""
        onAccountPageReady: Qt.openUrlExternally(url)
    }

    function lastSeen(ms) {
        if (!ms) {
            return qsTr("Never seen")
        }
        var when = new Date(ms)
        return qsTr("Last active %1").arg(Format.formatDate(
                when,
                when.getFullYear() === new Date().getFullYear()
                ? Formatter.TimepointRelative : Formatter.DateMedium))
    }

    function verifiedText(verified) {
        if (verified === true) {
            return qsTr("Verified")
        }
        if (verified === false) {
            return qsTr("Not verified")
        }
        return qsTr("No encryption keys")
    }

    function askRemove(device) {
        page.message = ""
        pageStack.push(Qt.resolvedUrl("RemoveDeviceDialog.qml"), {
                           deviceId: device.deviceId,
                           deviceName: device.name || device.deviceId,
                           oauth: matrix.devices.oauth
                       })
    }

    SilicaListView {
        id: list

        anchors.fill: parent
        currentIndex: -1
        model: matrix.devices.devices

        header: Column {
            width: list.width

            PageHeader {
                title: qsTr("Devices")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("Every device signed in to your account. Sign out the ones you no longer use: each can read your encrypted messages.")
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

            Item {
                width: 1
                height: Theme.paddingMedium
            }
        }

        PullDownMenu {
            busy: matrix.devices.loading || matrix.devices.removing.length > 0

            MenuItem {
                text: qsTr("Link a new device")
                onClicked: pageStack.push(Qt.resolvedUrl("QrLinkPage.qml"),
                                          { role: "grant", mode: "scan" })
            }
            MenuItem {
                text: qsTr("Refresh")
                enabled: !matrix.devices.loading
                onClicked: matrix.devices.refresh()
            }
        }

        delegate: ListItem {
            id: row

            readonly property var device: modelData
            readonly property bool own: device.own === true

            contentHeight: texts.height + 2 * Theme.paddingMedium
            enabled: !own && matrix.devices.removing.length === 0
            menu: own ? null : rowMenu
            onClicked: if (!own) openMenu()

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
                    text: row.device.name || row.device.deviceId
                }

                Label {
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    font.pixelSize: Theme.fontSizeExtraSmall
                    color: Theme.secondaryColor
                    text: (row.own ? qsTr("This device") + " · " : "")
                          + row.device.deviceId + " · " + page.lastSeen(row.device.lastSeen)
                }

                Label {
                    width: parent.width
                    font.pixelSize: Theme.fontSizeExtraSmall
                    color: row.device.verified === false ? Theme.errorColor : Theme.secondaryHighlightColor
                    text: page.verifiedText(row.device.verified)
                }
            }

            Component {
                id: rowMenu

                ContextMenu {
                    MenuItem {
                        text: qsTr("Sign out this device")
                        onClicked: page.askRemove(row.device)
                    }
                }
            }
        }

        ViewPlaceholder {
            enabled: list.count === 0 && !matrix.devices.loading
            text: qsTr("No devices listed")
            hintText: qsTr("Pull down to ask the server again.")
        }

        BusyIndicator {
            anchors.centerIn: parent
            size: BusyIndicatorSize.Large
            running: matrix.devices.loading && list.count === 0
        }

        VerticalScrollDecorator { }
    }
}
