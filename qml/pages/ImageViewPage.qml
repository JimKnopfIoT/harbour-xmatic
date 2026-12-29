import QtQuick 2.5
import Sailfish.Silica 1.0
import Sailfish.Share 1.0

// Full size view of an attachment. Until the original arrives the thumbnail
// already on disk is shown, so the picture never blinks away.
Page {
    id: page

    /// Cache key of the full size image; the thumbnail uses a different one.
    property string mediaKey
    /// What the picture is drawn from: only `matrix.imageSource`, never a path.
    property string source: ""
    /// The file on disk, for saving, sharing and forwarding; set while `source`
    /// stays empty for a picture that is not drawn (SVG, oversized).
    property string filePath: ""
    readonly property bool refused: page.filePath.length > 0 && page.source.length === 0
    /// The fetch failed - refused, dropped, given up on. Without it the indicator
    /// turns for the life of the page over something that is not coming.
    property bool mediaFailed: false
    property bool failedForGood: false
    /// What `requestMedia` was asked with - source, thumbnail, size, limit - to ask again.
    property var request: ({})
    /// Name the picture gets when saved, taken from the message.
    property string fileName: ""
    property string mimeType: "image/jpeg"

    property string savedTo: ""

    /// Read from the file's header once it is on disk, never from its name:
    /// `mayAnimate` is the only thing bounding what a frame may cost. A binding,
    /// so it is asked whenever the file changes and never before there is one.
    readonly property var facts: page.source.length > 0
                                 ? matrix.imageFactsForPath(page.source) : ({})
    readonly property bool animatable: page.facts.mayAnimate === true

    /// Off until asked. Nothing in this app moves by itself, and one running
    /// animation at a time is the whole exposure.
    property bool playing: false

    onSourceChanged: page.playing = false

    function take(key) {
        var path = matrix.mediaPath(key)
        if (path.length > 0) {
            page.filePath = "file://" + path
            page.source = matrix.imageSource(key)
        }
    }

    function retry() {
        page.mediaFailed = false
        matrix.requestMedia(page.mediaKey, page.request.source, page.request.thumbnail === true,
                            page.request.size || 0, page.request.limit || 0)
    }

    Component.onCompleted: take(page.mediaKey)

    allowedOrientations: Orientation.All

    Connections {
        target: matrix
        onMediaFailed: {
            if (key === page.mediaKey) {
                page.failedForGood = permanent
                page.mediaFailed = true
            }
        }

        onMediaReady: {
            if (key === page.mediaKey) {
                page.mediaFailed = false
                // The file is here either way - "Save" and "Share" work from the
                // pulley. A refused one is only not handed to a decoder.
                page.take(key)
            }
        }
    }

    SilicaFlickable {
        id: flickable

        anchors.fill: parent
        clip: true

        PullDownMenu {
            MenuItem {
                text: qsTr("Forward")
                enabled: page.filePath.length > 0
                onClicked: pageStack.push(Qt.resolvedUrl("ForwardPage.qml"), {
                                              path: page.filePath,
                                              mimeType: page.mimeType
                                          })
            }

            MenuItem {
                text: qsTr("Share")
                enabled: page.filePath.length > 0
                onClicked: {
                    shareAction.resources = [page.filePath]
                    shareAction.trigger()
                }
            }

            MenuItem {
                text: qsTr("Save to gallery")
                enabled: page.filePath.length > 0
                onClicked: {
                    var saved = matrix.saveToPictures(page.filePath, page.fileName)
                    page.savedTo = saved
                    savedBanner.restart()
                }
            }
        }
        // A rotation changes what "fitted" means, and the sizes are no longer bound
        // after the first zoom, so the zoom starts over.
        onWidthChanged: fitContent()
        onHeightChanged: fitContent()

        function fitContent() {
            contentWidth = width
            contentHeight = height
            returnToBounds()
        }

        // Set once and then owned by `resizeContent()`: zooming rewrites these, which
        // is what makes the picture grow around the fingers.
        contentWidth: width
        contentHeight: height

        // Zoom that stays under the fingers: scaling the picture grows it around its
        // middle, so the pinched spot wanders off.
        PinchArea {
            id: zoom

            width: Math.max(flickable.contentWidth, flickable.width)
            height: Math.max(flickable.contentHeight, flickable.height)

            /// How far in the picture may go, as a multiple of the fitted size.
            readonly property real maximumZoom: 6.0

            property real startWidth: 0
            property real startHeight: 0

            onPinchStarted: {
                startWidth = flickable.contentWidth
                startHeight = flickable.contentHeight
            }

            onPinchUpdated: {
                flickable.contentX += pinch.previousCenter.x - pinch.center.x
                flickable.contentY += pinch.previousCenter.y - pinch.center.y

                var wanted = startWidth * pinch.scale
                var least = flickable.width
                var most = flickable.width * maximumZoom
                var target = Math.max(least, Math.min(wanted, most))
                flickable.resizeContent(target, startHeight * (target / startWidth),
                                        pinch.center)
            }

            onPinchFinished: flickable.returnToBounds()

            Image {
                id: picture

                autoTransform: true

                // The picture *is* the content: growing the content grows it,
                // and panning is then the flickable's ordinary job.
                width: flickable.contentWidth
                height: flickable.contentHeight
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                // A ceiling on the decode, not on the zoom: the allocation must not be the
                // sender's decision. Three times the view keeps a deep zoom sharp.
                sourceSize.width: Math.min(2048, Math.round(flickable.width * 3))
                // Both axes, for the same reason as in the conversation: a
                // width alone lets the height follow the sender's aspect ratio.
                sourceSize.height: Math.min(2048, Math.round(flickable.height * 3))
                smooth: true
                source: page.source
                visible: !page.playing
            }

            // Only while it plays, and only ever this one. `cache` is false
            // because the default keeps every frame as a pixmap; there is no
            // `sourceSize` to write, so the ceiling was taken before loading.
            AnimatedImage {
                id: movie

                width: flickable.contentWidth
                height: flickable.contentHeight
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                cache: false
                smooth: true
                visible: page.playing
                playing: page.playing
                source: page.playing ? page.source : ""
            }

            MouseArea {
                anchors.fill: parent
                // Double tap toggles fit and magnification - the gesture people try first. It
                // zooms around the tapped point, like the pinch.
                onDoubleClicked: {
                    var zoomedIn = flickable.contentWidth > flickable.width * 1.05
                    var target = zoomedIn ? flickable.width : flickable.width * 2.5
                    flickable.resizeContent(target,
                                            flickable.contentHeight
                                            * (target / flickable.contentWidth),
                                            Qt.point(mouse.x, mouse.y))
                    flickable.returnToBounds()
                }
            }
        }
    }

    // The one way in and out of the animation. An icon over the still, the same
    // mark a video carries in the conversation; nothing moves until it is hit.
    IconButton {
        anchors.centerIn: parent
        visible: page.animatable && !page.playing
        icon.source: "image://theme/icon-l-play?" + Theme.lightPrimaryColor
        onClicked: page.playing = true
    }

    IconButton {
        anchors {
            bottom: parent.bottom
            bottomMargin: Theme.paddingLarge
            horizontalCenter: parent.horizontalCenter
        }
        visible: page.playing
        icon.source: "image://theme/icon-m-pause"
        onClicked: page.playing = false
    }

    BusyIndicator {
        anchors.centerIn: parent
        size: BusyIndicatorSize.Large
        running: page.filePath.length === 0 && !page.mediaFailed
    }

    AttachmentFailure {
        failed: page.mediaFailed
        permanent: page.failedForGood
        inView: page.status === PageStatus.Active && Qt.application.active
        text: qsTr("This attachment could not be loaded")
        onRetry: page.retry()
    }

    Label {
        anchors.centerIn: parent
        width: parent.width - 4 * Theme.horizontalPageMargin
        visible: page.refused && !page.mediaFailed
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        color: Theme.secondaryColor
        textFormat: Text.PlainText
        text: qsTr("This picture is not shown on this device. Save or share it from the pull-down menu.")
    }

    ShareAction {
        id: shareAction

        mimeType: page.mimeType
        title: qsTr("Share picture")
    }

    // A short confirmation instead of a system notification: saving is a small
    // action and does not deserve to leave the app.
    Rectangle {
        id: savedNotice

        anchors {
            bottom: parent.bottom
            bottomMargin: Theme.paddingLarge
            horizontalCenter: parent.horizontalCenter
        }
        width: noticeLabel.width + 2 * Theme.paddingLarge
        height: noticeLabel.height + 2 * Theme.paddingMedium
        radius: Theme.paddingMedium
        color: Theme.rgba(Theme.highlightDimmerColor, 0.9)
        opacity: 0

        Label {
            id: noticeLabel

            anchors.centerIn: parent
            font.pixelSize: Theme.fontSizeSmall
            color: Theme.primaryColor
            text: page.savedTo.length > 0 ? qsTr("Saved to gallery") : qsTr("Could not save")
        }

        Behavior on opacity { FadeAnimation { } }
    }

    Timer {
        id: savedBanner

        interval: 2500
        onTriggered: savedNotice.opacity = 0
        onRunningChanged: {
            if (running) {
                savedNotice.opacity = 1
            }
        }
    }
}
