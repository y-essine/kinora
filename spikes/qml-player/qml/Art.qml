import QtQuick

// A cover with rounded corners. With two sources it shows A, B, or anything
// between (`blend`), which is how a crossfade looks.
Item {
    id: art

    property string sourceA
    property string sourceB
    property real blend: 0
    property real radius: 12
    // B comes in as a soft sweep instead of a plain fade.
    property bool wipe: false
    // The side pictures are decoded at; small ones cost little memory.
    property int decode: 512
    property color empty: Theme.surface2
    // A large picture that seldom changes (the sleeve, the record's label):
    // in Light it is drawn once and kept, not shaded again every frame.
    property bool still: false
    readonly property bool ready: a.status === Image.Ready

    Image {
        id: a
        visible: false
        source: art.sourceA
        asynchronous: true
        fillMode: Image.PreserveAspectCrop
        sourceSize: Qt.size(Theme.decodeSide(art.decode), Theme.decodeSide(art.decode))
    }

    Image {
        id: b
        visible: false
        source: art.sourceB
        asynchronous: true
        fillMode: Image.PreserveAspectCrop
        sourceSize: Qt.size(Theme.decodeSide(art.decode), Theme.decodeSide(art.decode))
    }

    ShaderEffect {
        readonly property var sourceA: a
        readonly property var sourceB: art.sourceB.length > 0 ? b : a
        readonly property real blend: art.sourceB.length > 0 ? art.blend : 0
        readonly property real radius: Math.min(art.radius, Math.min(width, height) / 2)
        readonly property real readyA: a.status === Image.Ready ? 1 : 0
        readonly property real readyB: art.sourceB.length > 0 ? (b.status === Image.Ready ? 1 : 0) : readyA
        readonly property real aspectA: a.implicitHeight > 0 ? a.implicitWidth / a.implicitHeight : 1
        readonly property real aspectB: art.sourceB.length > 0 ? (b.implicitHeight > 0 ? b.implicitWidth / b.implicitHeight : 1) : aspectA
        readonly property real wipe: art.wipe ? 1 : 0
        readonly property size size: Qt.size(width, height)
        readonly property color empty: art.empty

        anchors.fill: parent
        fragmentShader: Theme.shader("art")
        layer.enabled: art.still && Theme.lite
    }
}
