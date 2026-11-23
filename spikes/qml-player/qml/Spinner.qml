import QtQuick
import QtQuick.Shapes

// Turns only while it is shown.
Item {
    id: spinner

    property real size: 20
    property color color: Theme.accent
    property real stroke: Math.max(2, size / 9)

    implicitWidth: size
    implicitHeight: size

    Shape {
        id: arc
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeColor: spinner.color
            strokeWidth: spinner.stroke
            fillColor: "transparent"
            capStyle: ShapePath.RoundCap
            PathAngleArc {
                centerX: spinner.width / 2
                centerY: spinner.height / 2
                radiusX: (spinner.width - spinner.stroke) / 2
                radiusY: (spinner.height - spinner.stroke) / 2
                startAngle: 0
                sweepAngle: 250
            }
        }

        RotationAnimator on rotation {
            from: 0
            to: 360
            duration: 900
            loops: Animation.Infinite
            running: spinner.visible && spinner.opacity > 0
        }
    }
}
