import QtQuick 2.0
import Sailfish.Silica 1.0
import Sailfish.Pickers 1.0

// Room key export and import (src/roomkeyactions.cpp). Passphrases leave the
// fields the moment they are sent, and whenever the app goes to the background.
Page {
    id: page

    allowedOrientations: Orientation.All

    property string importPath: ""
    property string importName: ""
    property string message: ""
    property bool messageIsError: false

    function clearFields() {
        exportPassphrase.text = ""
        exportRepeat.text = ""
        importPassphrase.text = ""
    }

    function say(text, isError) {
        page.message = text
        page.messageIsError = isError
    }

    function startExport() {
        var passphrase = exportPassphrase.text
        var repeat = exportRepeat.text
        clearFields()
        exportPassphrase.focus = false
        exportRepeat.focus = false
        say("", false)
        matrix.roomKeys.exportKeys(passphrase, repeat)
        passphrase = ""
        repeat = ""
    }

    function startImport() {
        var passphrase = importPassphrase.text
        clearFields()
        importPassphrase.focus = false
        say("", false)
        matrix.roomKeys.importKeys(page.importPath, passphrase)
        passphrase = ""
    }

    Component.onDestruction: clearFields()

    readonly property bool appForeground: Qt.application.active
    onAppForegroundChanged: {
        if (!appForeground) {
            clearFields()
        }
    }

    Connections {
        target: matrix.roomKeys
        onExported: page.say(qsTr("%n room keys written to %1 in the folder %2. The file opens only with the passphrase.", "", count)
                             .arg(fileName).arg(matrix.roomKeys.folderName), false)
        onImported: page.say(qsTr("%n of the room keys in the file were new here.", "", imported)
                             + " " + qsTr("The file holds %n room keys.", "", total), false)
        onFailed: page.say(message, true)
    }

    SilicaFlickable {
        anchors.fill: parent
        contentHeight: column.height + Theme.paddingLarge

        Column {
            id: column

            width: page.width
            spacing: Theme.paddingMedium

            PageHeader {
                title: qsTr("Room keys")
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("A room key export is a file with the keys of your encrypted messages, locked with a passphrase you choose. Any Matrix client can read it back. Whoever has the file and the passphrase can read your encrypted history.")
            }

            SectionHeader {
                text: qsTr("Export")
            }

            PasswordField {
                id: exportPassphrase

                width: parent.width
                label: qsTr("Passphrase, at least %n characters", "", matrix.roomKeys.minimumLength)
                placeholderText: qsTr("Passphrase")
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData | Qt.ImhNoAutoUppercase
                showEchoModeToggle: false
                enabled: !matrix.roomKeys.busy
                EnterKey.iconSource: "image://theme/icon-m-enter-next"
                EnterKey.onClicked: exportRepeat.focus = true
            }

            PasswordField {
                id: exportRepeat

                width: parent.width
                label: exportRepeat.text.length > 0 && exportRepeat.text !== exportPassphrase.text
                       ? qsTr("The passphrases differ")
                       : qsTr("Repeat the passphrase")
                placeholderText: qsTr("Repeat the passphrase")
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData | Qt.ImhNoAutoUppercase
                showEchoModeToggle: false
                enabled: !matrix.roomKeys.busy
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.enabled: exportButton.enabled
                EnterKey.onClicked: page.startExport()
            }

            WrapButton {
                id: exportButton

                anchors.horizontalCenter: parent.horizontalCenter
                label: qsTr("Export room keys")
                enabled: !matrix.roomKeys.busy
                         && exportPassphrase.text.length >= matrix.roomKeys.minimumLength
                         && exportRepeat.text === exportPassphrase.text
                onClicked: page.startExport()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("The file is written into %1 and read back with the passphrase before it counts. An earlier export is never replaced.").arg(matrix.roomKeys.folderName)
            }

            SectionHeader {
                text: qsTr("Import")
            }

            ValueButton {
                label: qsTr("File")
                value: page.importName.length > 0 ? page.importName : qsTr("Choose")
                enabled: !matrix.roomKeys.busy
                onClicked: pageStack.push(filePicker)
            }

            PasswordField {
                id: importPassphrase

                width: parent.width
                label: qsTr("Passphrase of the file")
                placeholderText: qsTr("Passphrase of the file")
                inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData | Qt.ImhNoAutoUppercase
                showEchoModeToggle: false
                enabled: !matrix.roomKeys.busy
                EnterKey.iconSource: "image://theme/icon-m-enter-accept"
                EnterKey.enabled: importButton.enabled
                EnterKey.onClicked: page.startImport()
            }

            WrapButton {
                id: importButton

                anchors.horizontalCenter: parent.horizontalCenter
                label: qsTr("Import room keys")
                enabled: !matrix.roomKeys.busy && page.importPath.length > 0
                         && importPassphrase.text.length > 0
                onClicked: page.startImport()
            }

            Label {
                x: Theme.horizontalPageMargin
                width: parent.width - 2 * Theme.horizontalPageMargin
                wrapMode: Text.Wrap
                font.pixelSize: Theme.fontSizeExtraSmall
                color: Theme.secondaryColor
                text: qsTr("Keys this device already holds stay as they are. Nothing is deleted.")
            }

            BusyIndicator {
                anchors.horizontalCenter: parent.horizontalCenter
                size: BusyIndicatorSize.Medium
                running: matrix.roomKeys.busy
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
        }

        VerticalScrollDecorator { }
    }

    Component {
        id: filePicker

        FilePickerPage {
            title: qsTr("Room key export")
            onSelectedContentPropertiesChanged: {
                if (selectedContentProperties.filePath.length > 0) {
                    page.importPath = selectedContentProperties.filePath
                    page.importName = selectedContentProperties.filePath.split("/").pop()
                }
            }
        }
    }
}
