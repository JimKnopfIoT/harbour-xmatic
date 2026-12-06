import QtQuick 2.0
import QtMultimedia 5.6
import Sailfish.Silica 1.0

// The back camera, read a few times a second until a code turns up
// (matrix.qrLink.scanned). Released as soon as it is not active.
Item {
    id: scanner

    property bool active
    property bool failed

    height: width

    Rectangle {
        anchors.fill: parent
        color: "black"
    }

    Camera {
        id: camera
        captureMode: Camera.CaptureViewfinder
        position: Camera.BackFace
        focus.focusMode: Camera.FocusContinuous
        cameraState: scanner.active ? Camera.ActiveState : Camera.UnloadedState
        onError: {
            scanner.failed = true
            console.warn("xmatic: camera error:", camera.errorString)
        }
    }

    VideoOutput {
        id: viewfinder
        anchors.fill: parent
        source: camera
        fillMode: VideoOutput.PreserveAspectCrop
    }

    Label {
        anchors.centerIn: parent
        width: parent.width - 2 * Theme.paddingLarge
        visible: scanner.failed
        wrapMode: Text.Wrap
        horizontalAlignment: Text.AlignHCenter
        color: Theme.highlightColor
        text: qsTr("The camera is not available.")
    }

    // A timer that declines to act re-arms itself: it is repeating.
    Timer {
        interval: 300
        repeat: true
        running: scanner.active && camera.cameraStatus === Camera.ActiveStatus
        onTriggered: matrix.qrLink.scanFrame(viewfinder)
    }
}
