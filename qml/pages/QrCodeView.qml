import QtQuick 2.0

// A QR code from rows of modules ('1' dark), dark on white with a quiet zone,
// whatever the ambience: a scanner needs the contrast.
Canvas {
    id: view

    property int size
    property string modules

    height: width
    onSizeChanged: requestPaint()
    onModulesChanged: requestPaint()
    onWidthChanged: requestPaint()

    onPaint: {
        var ctx = getContext("2d")
        ctx.fillStyle = "#ffffff"
        ctx.fillRect(0, 0, width, height)
        if (size <= 0 || modules.length !== size * size) {
            return
        }
        var cell = width / (size + 8)
        ctx.fillStyle = "#000000"
        for (var y = 0; y < size; ++y) {
            for (var x = 0; x < size; ++x) {
                if (modules.charAt(y * size + x) === "1") {
                    ctx.fillRect(Math.floor((x + 4) * cell), Math.floor((y + 4) * cell),
                                 Math.ceil(cell), Math.ceil(cell))
                }
            }
        }
    }
}
