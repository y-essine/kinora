import QtQuick

// The player's controls, along the bottom of the picture: the line of the
// video with its chapters, then play, next, the volume and the time on the
// left, captions, the menu and the sizes on the right.
Item {
    id: controls

    required property var stage
    required property var view

    // Something of it is in use: it stays while it is.
    readonly property bool held: seek.held || volume.pressed || hover.hovered
    readonly property bool roomy: width >= 720
    readonly property string chapter: {
        const list = view.chapters;
        let name = "";
        for (let i = 0; i < list.length; i++) {
            if (stage.position + 0.25 >= list[i].start)
                name = list[i].name;
        }
        return name;
    }

    implicitHeight: 78

    HoverHandler { id: hover }

    Rectangle {
        anchors { fill: parent; topMargin: -64 }
        gradient: Gradient {
            GradientStop { position: 0; color: "transparent" }
            GradientStop { position: 1; color: Qt.rgba(0, 0, 0, 0.78) }
        }
    }
    // (A click between the buttons is not a click on the video.)
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.LeftButton; onWheel: wheel => wheel.accepted = false }

    WatchSeekBar {
        id: seek
        anchors { left: parent.left; right: parent.right; top: parent.top; leftMargin: 14; rightMargin: 14; topMargin: 4 }
        position: controls.stage.position
        duration: controls.stage.live ? 0 : controls.stage.duration
        ahead: controls.stage.mpv !== null ? controls.stage.mpv.cached : 0
        chapters: controls.view.chapters
        segments: controls.stage.segments
        onScrub: seconds => { if (controls.stage.mpv !== null) controls.stage.mpv.scrub(seconds); }
        onSeek: seconds => controls.stage.seekTo(seconds)
    }

    component Tool: LibraryButton {
        size: 38
        iconSize: 22
        quiet: true
    }

    Row {
        id: leftTools
        anchors { left: parent.left; leftMargin: 8; bottom: parent.bottom; bottomMargin: 7 }
        spacing: 2

        Tool {
            readonly property bool failed: controls.stage.failure.length > 0
            icon: failed ? "refresh" : (controls.stage.ended ? "replay" : (controls.stage.wanted ? "pause" : "play"))
            hint: failed ? "Try again" : (controls.stage.ended ? "Watch again (K)" : (controls.stage.wanted ? "Pause (K)" : "Play (K)"))
            iconSize: 26
            onActivated: failed ? controls.stage.retry() : controls.stage.toggle()
        }
        Tool {
            visible: controls.view.nextClip !== null
            icon: "next"
            hint: "Next (N)"
            onActivated: controls.view.next()
        }
        Tool {
            // (In a split, the half without the sound: a click brings it here, and keeps it.)
            readonly property bool away: controls.stage.silenced
            icon: away || controls.view.saved.muted || controls.view.saved.volume === 0 ? "volume-off" : (controls.view.saved.volume < 50 ? "volume-low" : "volume")
            hint: away ? "The sound is on the other side. Click to keep it here" : (controls.view.saved.muted ? "Unmute (M)" : "Mute (M)")
            opacity: away ? 0.6 : 1
            onActivated: away ? controls.stage.host.hear(controls.stage.side ? "side" : "main", true) : controls.stage.toggleMute()
        }
        TinySlider {
            id: volume
            readonly property bool pressed: false
            visible: !controls.stage.compact || controls.width >= 620
            anchors.verticalCenter: parent.verticalCenter
            width: controls.roomy ? 84 : 56
            value: controls.view.saved.muted ? 0 : controls.view.saved.volume / 100
            tone: "white"
            onMoved: value => controls.stage.setVolume(value * 100)
        }
        Item { width: 12; height: 1 }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: controls.stage.live ? "LIVE" : Theme.clock(controls.stage.position) + " / " + Theme.clock(controls.stage.duration)
            color: "white"
            font.pixelSize: 13
            font.weight: controls.stage.live ? Font.Bold : Font.Medium
            font.features: { "tnum": 1 }
        }
        // The chapter that plays.
        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: controls.chapter.length > 0 && controls.roomy
            leftPadding: 10
            width: Math.min(implicitWidth, Math.max(0, controls.width - rightTools.width - x - 40))
            elide: Text.ElideRight
            text: "·  " + controls.chapter
            color: Qt.rgba(1, 1, 1, 0.78)
            font.pixelSize: 13
        }
    }

    Row {
        id: rightTools
        anchors { right: parent.right; rightMargin: 8; bottom: parent.bottom; bottomMargin: 7 }
        spacing: 2

        // The connection counts its data and the picture was held down for it.
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            visible: controls.view.play.capped === true && controls.roomy
            width: note.implicitWidth + 34
            height: 26
            radius: 13
            color: Qt.rgba(1, 1, 1, 0.14)
            LibraryIcon { x: 9; anchors.verticalCenter: parent.verticalCenter; name: "signal"; size: 14; color: Theme.accent }
            Text {
                id: note
                x: 27
                anchors.verticalCenter: parent.verticalCenter
                text: controls.view.play.height + "p · metered connection"
                color: "white"
                font.pixelSize: 12
                font.weight: Font.DemiBold
            }
        }
        Item { width: 6; height: 1 }
        Tool {
            visible: controls.stage.speed !== 1
            icon: "speed"
            label: controls.stage.speed + "×"
            hint: "Speed"
            lit: true
            onActivated: controls.stage.openMenu("speed")
        }
        Tool {
            visible: !controls.stage.compact || controls.width >= 520
            icon: "captions"
            hint: controls.stage.captions.length === 0 ? "No captions for this video" : (controls.stage.caption >= 0 ? "Captions off (C)" : "Captions (C)")
            lit: controls.stage.caption >= 0
            opacity: controls.stage.captions.length === 0 ? 0.4 : 1
            onActivated: controls.stage.toggleCaptions()
        }
        Tool {
            icon: "settings"
            hint: "Quality, speed, captions"
            iconSize: 20
            lit: controls.stage.menuOpen
            onActivated: controls.stage.menuOpen ? controls.stage.closeMenu() : controls.stage.openMenu("main")
        }
        // ---- A split's own: which side is which, where the sound stays, and out of it ----
        Tool {
            visible: controls.stage.compact
            icon: "swap"
            hint: "Swap sides (X)"
            iconSize: 20
            onActivated: controls.stage.host.swapSides()
        }
        Tool {
            visible: controls.stage.compact
            icon: "lock"
            hint: controls.stage.host.audioLock ? "The sound stays on one side. Click to let it follow the pointer (A)" : "Keep the sound on this side (A)"
            iconSize: 18
            lit: controls.stage.host.audioLock && !controls.stage.silenced
            onActivated: controls.stage.host.audioLock && !controls.stage.silenced ? controls.stage.host.unlockAudio() : controls.stage.host.hear(controls.stage.side ? "side" : "main", true)
        }
        Tool {
            visible: controls.stage.compact
            icon: "close"
            hint: "Close this side (Ctrl+W)"
            iconSize: 18
            onActivated: controls.stage.host.closeSideOf(controls.stage.side)
        }
        Tool {
            visible: controls.stage.layout !== "full" && !controls.stage.compact
            icon: "mini"
            hint: "Keep watching in the corner (I)"
            iconSize: 20
            onActivated: controls.view.minimize()
        }
        Tool {
            visible: controls.stage.layout !== "full" && !controls.stage.compact
            icon: "theater"
            hint: controls.view.theater ? "Default view (T)" : "Theater (T)"
            lit: controls.view.theater
            onActivated: controls.view.toggleTheater()
        }
        Tool {
            icon: controls.stage.layout === "full" ? "fullscreen-exit" : "fullscreen"
            hint: controls.stage.layout === "full" ? "Leave fullscreen (F)" : "Fullscreen (F)"
            iconSize: 26
            onActivated: controls.view.toggleFullscreen()
        }
    }
}
