import QtQuick

// The listener's own profile, to change: the name they show, a line about
// them, their profile song (its cover is the label of their record), and who
// may see what.
Item {
    id: pane

    required property var social
    // Who plays: `gutter`, and `heard`, the song that plays now ({ id, ... }; id "" for none).
    required property var view
    readonly property var me: social.me || ({ name: "", display: "", bio: "", public: false, share_listening: true, song: null })
    readonly property bool typing: display.activeFocus || bio.activeFocus
    readonly property bool dirty: display.text.trim() !== (me.display || "") || bio.text.trim() !== (me.bio || "")
    property bool saving: false
    signal opened(var entry)
    signal done()

    function save() {
        if (!dirty || saving)
            return;
        saving = true;
        social.saveProfile({ display: display.text.trim(), bio: bio.text.trim() }, ok => {
            saving = false;
            if (ok) {
                social.said("Profile saved");
                done();
            }
        });
    }

    Component.onCompleted: {
        display.text = me.display || "";
        bio.text = me.bio || "";
    }

    Flickable {
        SmoothScroll {}
        anchors.fill: parent
        contentHeight: form.height + 40
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        Column {
            id: form
            x: pane.view.gutter
            y: 10
            width: Math.min(560, parent.width - pane.view.gutter * 2)

            Item {
                width: parent.width
                height: 40
                Text { x: 44; anchors.verticalCenter: parent.verticalCenter; text: "Edit profile"; color: Theme.text; font.pixelSize: 22; font.weight: Font.ExtraBold; font.letterSpacing: -0.4 }
                TextButton {
                    anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                    implicitHeight: 36
                    primary: true
                    label: pane.saving ? "Saving…" : "Save"
                    enabled: pane.dirty && !pane.saving
                    onActivated: pane.save()
                }
            }

            Label { text: "Name" }
            Rectangle {
                width: parent.width
                height: 44
                radius: 12
                color: Theme.glass
                border.width: display.activeFocus ? 2 : 1
                border.color: display.activeFocus ? Theme.accent : Theme.line
                TextInput {
                    id: display
                    anchors { fill: parent; leftMargin: 14; rightMargin: 14 }
                    verticalAlignment: TextInput.AlignVCenter
                    color: Theme.text
                    selectionColor: Theme.alpha(Theme.accent, 0.45)
                    selectedTextColor: Theme.text
                    selectByMouse: true
                    clip: true
                    maximumLength: 40
                    font.pixelSize: 15
                    Accessible.name: "The name you show"
                    Keys.onReturnPressed: pane.save()
                    Text { anchors.verticalCenter: parent.verticalCenter; visible: display.text.length === 0 && display.preeditText.length === 0; text: pane.me.name; color: Theme.textFaint; font.pixelSize: 15 }
                }
            }
            Hint { text: "Shown instead of @" + pane.me.name + ", which stays how people find you." }

            Label { text: "Bio" }
            Rectangle {
                width: parent.width
                height: Math.max(84, bio.implicitHeight + 24)
                radius: 12
                color: Theme.glass
                border.width: bio.activeFocus ? 2 : 1
                border.color: bio.activeFocus ? Theme.accent : Theme.line
                TextEdit {
                    id: bio
                    anchors { fill: parent; margins: 12; leftMargin: 14; rightMargin: 14 }
                    color: Theme.text
                    selectionColor: Theme.alpha(Theme.accent, 0.45)
                    selectedTextColor: Theme.text
                    selectByMouse: true
                    wrapMode: TextEdit.Wrap
                    font.pixelSize: 15
                    Accessible.name: "A line about you"
                    // (150 characters, as the server takes.)
                    onTextChanged: if (length > 150) remove(150, length)
                    Text { visible: bio.text.length === 0 && bio.preeditText.length === 0; text: "A line about you and your music"; color: Theme.textFaint; font.pixelSize: 15 }
                }
            }
            Hint { text: bio.length + " of 150" }

            // ------------------------------------------- the profile song
            Label { text: "Profile song" }
            Rectangle {
                width: parent.width
                height: 64
                radius: 12
                color: Theme.glass

                Avatar { id: record; x: 10; anchors.verticalCenter: parent.verticalCenter; user: pane.me; size: 44 }
                Column {
                    anchors { left: record.right; leftMargin: 12; right: songActs.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                    spacing: 2
                    Text { width: parent.width; elide: Text.ElideRight; text: pane.me.song ? pane.me.song.title : "No profile song"; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
                    Text { width: parent.width; elide: Text.ElideRight; text: pane.me.song ? pane.me.song.artist : "Pick one below, or from any song’s menu"; color: Theme.textDim; font.pixelSize: 12 }
                }
                Row {
                    id: songActs
                    anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                    spacing: 6
                    TextButton {
                        implicitHeight: 34
                        visible: pane.view.heard.id.length > 0 && !(pane.me.song && pane.me.song.id === pane.view.heard.id)
                        label: "Use what plays"
                        onActivated: pane.social.saveProfile({ profile_song: pane.social.tidy(pane.view.heard) }, ok => { if (ok) pane.social.said("Profile song set"); })
                    }
                    LibraryButton {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !!pane.me.song
                        icon: "close"
                        hint: "No profile song"
                        size: 34
                        iconSize: 16
                        quiet: true
                        onActivated: pane.social.saveProfile({ profile_song: null }, null)
                    }
                }
            }
            Hint { text: "Its cover becomes the label of your record. Everyone who finds you sees it." }

            // ---------------------------------------------------- privacy
            Label { text: "Privacy" }
            Rectangle {
                width: parent.width
                height: privacy.height
                radius: 14
                color: Theme.surface2
                border.width: 1
                border.color: Theme.line

                Column {
                    id: privacy
                    width: parent.width
                    Choice {
                        title: "Public profile"
                        note: pane.me.public ? "Anyone can follow you and see your likes and playlists." : "Only people you approve see your likes and playlists."
                        on: pane.me.public === true
                        onFlipped: on => pane.social.saveProfile({ public: on }, null)
                    }
                    Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                    Choice {
                        title: "Share what I listen to"
                        note: pane.me.share_listening === false ? "Nobody sees what you play." : "People who can see your profile see what you play now."
                        on: pane.me.share_listening !== false
                        onFlipped: on => pane.social.saveProfile({ share_listening: on }, null)
                    }
                    Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                    Item {
                        width: parent.width
                        height: 56
                        Text { x: 14; anchors.verticalCenter: parent.verticalCenter; text: "Blocked accounts"; color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
                        LibraryIcon { anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter } name: "forward"; size: 20; color: Theme.textFaint }
                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: pane.opened({ kind: "people", list: "blocked", name: "" }) }
                    }
                }
            }
        }
    }

    component Label: Text {
        topPadding: 22
        bottomPadding: 8
        color: Theme.textDim
        font.pixelSize: 11
        font.weight: Font.Bold
        font.letterSpacing: 1.3
        font.capitalization: Font.AllUppercase
    }
    component Hint: Text {
        width: parent ? parent.width : 0
        topPadding: 6
        wrapMode: Text.WordWrap
        color: Theme.textFaint
        font.pixelSize: 12
    }
    component Choice: Item {
        id: choice
        property string title
        property string note
        property bool on: false
        signal flipped(bool on)
        width: parent ? parent.width : 0
        height: Math.max(60, texts.height + 24)
        Column {
            id: texts
            anchors { left: parent.left; leftMargin: 14; right: toggle.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
            spacing: 3
            Text { width: parent.width; text: choice.title; color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
            Text { width: parent.width; wrapMode: Text.WordWrap; text: choice.note; color: Theme.textFaint; font.pixelSize: 12; lineHeight: 1.15 }
        }
        Switch {
            id: toggle
            anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
            name: choice.title
            on: choice.on
            onFlipped: on => choice.flipped(on)
        }
    }
}
