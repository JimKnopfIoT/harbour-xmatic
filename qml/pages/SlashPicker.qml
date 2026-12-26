import QtQuick 2.0
import Sailfish.Silica 1.0
import "Slash.js" as Slash

// The commands, offered while the line holds nothing but the start of one.
Item {
    id: picker

    property string text: ""
    property bool active: true
    readonly property var names: active ? Slash.matches(text) : []

    signal picked(string name)
    /// Emitted on the press, before the field loses its focus to it.
    signal keepKeyboardRequested()

    function hint(name) {
        if (name === "me") {
            return qsTr("what you are doing")
        }
        if (name === "invite") {
            return qsTr("@name:server and a message")
        }
        return "#room:server"
    }

    width: parent.width
    height: names.length > 0 ? Theme.itemSizeSmall + Theme.paddingSmall : 0
    visible: height > 0
    clip: true

    Behavior on height { NumberAnimation { duration: 100 } }

    Flickable {
        anchors.fill: parent
        contentWidth: entries.width + 2 * Theme.horizontalPageMargin
        flickableDirection: Flickable.HorizontalFlick

        Row {
            id: entries

            x: Theme.horizontalPageMargin
            height: parent.height
            spacing: Theme.paddingLarge

            Repeater {
                model: picker.names

                MouseArea {
                    id: chip

                    height: entries.height
                    width: entry.width

                    onPressed: picker.keepKeyboardRequested()
                    onClicked: picker.picked(modelData)

                    Row {
                        id: entry

                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.paddingSmall

                        Label {
                            font.pixelSize: Theme.fontSizeSmall
                            color: chip.pressed ? Theme.highlightColor : Theme.primaryColor
                            textFormat: Text.PlainText
                            text: "/" + modelData
                        }

                        Label {
                            font.pixelSize: Theme.fontSizeSmall
                            color: Theme.secondaryColor
                            textFormat: Text.PlainText
                            text: picker.hint(modelData)
                        }
                    }
                }
            }
        }
    }
}
