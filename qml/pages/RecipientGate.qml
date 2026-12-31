import QtQuick 2.0
import Sailfish.Silica 1.0
import "Composing.js" as Composing

// The recipient warning for what is sent from outside a room. `passed` fires
// with `page` on top and the page stack at rest, so the page may leave at once.
Item {
    id: gate

    property Page page
    /// The room asked about, as handed to `ask`; null while nothing is pending.
    property var target: null
    readonly property bool busy: target !== null

    property bool _asking: false
    property bool _allowed: false

    signal passed(var room)

    anchors.fill: parent

    function ask(room) {
        if (gate.busy || pageStack.busy) {
            return
        }
        gate.target = room
        gate._asking = true
        limit.restart()
        matrix.checkRecipients(room.id)
    }

    function _clear() {
        limit.stop()
        gate._asking = false
        gate._allowed = false
        gate.target = null
    }

    function _answered(users, unknown) {
        limit.stop()
        gate._asking = false
        // Left in the meantime: nothing is sent behind the user's back.
        if (pageStack.busy || gate.page.status !== PageStatus.Active) {
            gate._clear()
            return
        }
        var pending = Composing.pendingUnverified(users, matrix)
        if (pending.length === 0 && !unknown) {
            gate._allowed = true
            gate._settle()
            return
        }
        var dialog = pageStack.push(Qt.resolvedUrl("UnverifiedRecipientsDialog.qml"),
                                    { users: pending, unknown: unknown })
        if (!dialog) {
            gate._clear()
            return
        }
        dialog.accepted.connect(function() { gate._allowed = true })
        dialog.rejected.connect(gate._clear)
    }

    function _settle() {
        if (!gate._allowed || pageStack.busy || gate.page.status !== PageStatus.Active) {
            return
        }
        var room = gate.target
        gate._clear()
        gate.passed(room)
    }

    Connections {
        target: matrix
        onRecipientsChecked: {
            if (gate._asking && roomId === gate.target.id) {
                gate._answered(users, false)
            }
        }
        onRecipientsCheckFailed: {
            if (gate._asking && roomId === gate.target.id) {
                gate._answered([], true)
            }
        }
    }

    Connections {
        target: pageStack
        onBusyChanged: gate._settle()
    }

    Connections {
        target: gate.page
        onStatusChanged: gate._settle()
    }

    // Without a network the core keeps asking; the send queue would take it.
    Timer {
        id: limit

        interval: 8000
        onTriggered: gate._answered([], true)
    }

    BusyIndicator {
        anchors.centerIn: parent
        size: BusyIndicatorSize.Large
        running: gate._asking
    }
}
