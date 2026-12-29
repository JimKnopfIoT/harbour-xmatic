import QtQuick 2.0
import Sailfish.Silica 1.0

// An attachment that did not arrive: the reason and a way to ask again. Asks by
// itself once when the connection is back, and only while somebody looks at it.
Column {
    id: failure

    property bool failed: false
    /// Gone or refused: only the button asks again.
    property bool permanent: false
    property bool inView: true
    property alias text: reason.text

    property bool askedByItself: false
    property bool backOnline: false

    signal retry(bool byItself)

    function consider() {
        if (failure.backOnline && failure.failed && failure.inView
                && !failure.permanent && !failure.askedByItself) {
            failure.backOnline = false
            failure.askedByItself = true
            failure.retry(true)
        }
    }

    anchors {
        left: parent.left
        right: parent.right
        verticalCenter: parent.verticalCenter
    }
    spacing: Theme.paddingLarge
    visible: failure.failed

    onInViewChanged: consider()

    Label {
        id: reason

        x: 2 * Theme.horizontalPageMargin
        width: parent.width - 2 * x
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        color: Theme.secondaryColor
        textFormat: Text.PlainText
    }

    WrapButton {
        anchors.horizontalCenter: parent.horizontalCenter
        label: qsTranslate("SessionOfflinePage", "Try again")
        onClicked: {
            failure.askedByItself = false
            failure.backOnline = false
            failure.retry(false)
        }
    }

    Connections {
        target: matrix
        onSyncStateChanged: {
            // Only a connection that came back after the failure counts.
            failure.backOnline = failure.failed && matrix.syncState === "running"
            failure.consider()
        }
    }
}
