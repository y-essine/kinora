import QtQuick

// Follow, Follow back, Requested or Following, for one person: a click
// follows (or asks to, of a private profile), and asks before it unfollows.
Rectangle {
    id: button

    required property var social
    required property var ask
    // A UserCard; its `rel` is kept up to date here after a click.
    required property var user
    property string following: user && user.rel && user.rel.following ? user.rel.following : "none"
    readonly property bool followsMe: user && user.rel ? user.rel.follows_me === true : false
    readonly property string label: following === "yes" ? "Following" : (following === "requested" ? "Requested" : (followsMe ? "Follow back" : "Follow"))
    readonly property bool strong: following === "none"
    // Someone else's follow state changed here.
    signal changed(string following)

    function act() {
        if (following === "none") {
            social.follow(user, now => { following = now; changed(now); });
            return;
        }
        const name = social.shown(user);
        const undo = () => social.unfollow(user, now => { following = now; changed(now); });
        if (following === "requested")
            undo();
        else
            ask.confirm("Unfollow " + name + "?", user.public ? "" : "Their profile is private: you would have to ask again to follow them.", "Unfollow", undo, true);
    }

    onUserChanged: following = user && user.rel && user.rel.following ? user.rel.following : "none"

    implicitWidth: text.implicitWidth + 28
    implicitHeight: 34
    radius: 17
    color: strong ? (area.containsMouse ? Qt.lighter(Theme.accent, 1.08) : Theme.accent) : (area.containsMouse ? Theme.glassHover : Theme.glass)
    border.width: activeFocus ? 2 : 0
    border.color: Theme.text
    scale: area.pressed ? 0.96 : 1
    activeFocusOnTab: true

    Accessible.role: Accessible.Button
    Accessible.name: label
    Keys.onReturnPressed: act()
    Keys.onSpacePressed: act()

    Behavior on color { ColorAnimation { duration: Theme.fast } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 90 } }

    Text {
        id: text
        anchors.centerIn: parent
        text: button.label
        color: button.strong ? Theme.accentInk : Theme.text
        font.pixelSize: 13
        font.weight: Font.Bold
    }
    MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: button.act() }
}
