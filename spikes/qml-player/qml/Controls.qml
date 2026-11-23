import QtQuick

// Previous, play/pause, next; under them the volume, the crossfade's length
// and the two ways of mixing.
Column {
    id: controls

    required property var dj
    property color tone: Theme.accent
    property bool compact: false
    signal decksRequested()

    spacing: compact ? 10 : 20

    Row {
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: controls.compact ? 20 : 28

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            icon: "previous"
            hint: "Previous"
            size: controls.compact ? 50 : 60
            iconSize: controls.compact ? 26 : 30
            enabled: controls.dj.canGoBack
            onActivated: controls.dj.previous()
        }
        PlayButton {
            anchors.verticalCenter: parent.verticalCenter
            size: controls.compact ? 66 : 84
            playing: controls.dj.playing
            tone: controls.tone
            onActivated: controls.dj.togglePlay()
        }
        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            icon: "next"
            hint: "Next"
            size: controls.compact ? 50 : 60
            iconSize: controls.compact ? 26 : 30
            enabled: controls.dj.queueCount > 0
            onActivated: controls.dj.next()
        }
    }

    Flow {
        id: options
        anchors.horizontalCenter: parent.horizontalCenter
        // One line when it fits; otherwise the groups wrap.
        width: Math.min(volumeGroup.width + fadeGroup.width + waysGroup.width + spacing * 2, controls.width)
        spacing: controls.compact ? 12 : 22

        Row {
            id: volumeGroup
            height: 34
            spacing: 8

            Item {
                anchors.verticalCenter: parent.verticalCenter
                width: 22
                height: 22
                Glyph {
                    anchors.centerIn: parent
                    size: 20
                    name: controls.dj.master <= 0.0001 ? "mute" : (controls.dj.master < 0.125 ? "volume-low" : "volume")
                    color: Theme.textDim
                }
                MouseArea {
                    property real before: 0.064
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        if (controls.dj.master > 0.0001) {
                            before = controls.dj.master;
                            controls.dj.setVolume(0);
                        } else {
                            controls.dj.setVolume(before);
                        }
                    }
                }
            }
            TinySlider {
                anchors.verticalCenter: parent.verticalCenter
                width: controls.compact ? 76 : 104
                // The slider follows loudness; the engine takes linear amplitude.
                value: Math.cbrt(controls.dj.master)
                Accessible.name: "Volume"
                onMoved: value => controls.dj.setVolume(value * value * value)
            }
        }

        Row {
            id: fadeGroup
            height: 34
            spacing: 8

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "Crossfade"
                color: Theme.textDim
                font.pixelSize: controls.compact ? 12 : 13
            }
            TinySlider {
                anchors.verticalCenter: parent.verticalCenter
                width: controls.compact ? 76 : 104
                steps: 12
                value: controls.dj.crossfade / 12
                Accessible.name: "Crossfade length"
                onMoved: value => controls.dj.setCrossfadeSeconds(Math.round(value * 12))
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: controls.compact ? 26 : 30
                text: controls.dj.crossfade < 0.5 ? "Cut" : Math.round(controls.dj.crossfade) + " s"
                color: Theme.text
                font.pixelSize: controls.compact ? 12 : 13
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
            }
        }

        Row {
            id: waysGroup
            height: 34
            spacing: 8

            ToggleChip {
                anchors.verticalCenter: parent.verticalCenter
                label: "Match Beats"
                compact: controls.compact
                checked: controls.dj.matchBeats
                onToggled: on => controls.dj.setMatch(on)
            }
            ToggleChip {
                anchors.verticalCenter: parent.verticalCenter
                label: "Start on the Beat"
                compact: controls.compact
                checked: controls.dj.startOnBeat
                onToggled: on => controls.dj.setOnBeat(on)
            }
            IconButton {
                anchors.verticalCenter: parent.verticalCenter
                icon: "grip"
                label: "Decks"
                hint: "Decks: both waveforms and the beat match (D)"
                size: controls.compact ? 30 : 34
                iconSize: 16
                onActivated: controls.decksRequested()
            }
        }
    }
}
