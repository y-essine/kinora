import QtQuick
import org.kinora.spike as Kinora

// The listener's own library, for every screen: the liked songs and the
// playlists as lists, whether a song is liked, and the few things done to
// them. Kept on this computer and, signed in to Kinora, the same on the
// account's other devices (see src/mylib.rs).
Kinora.MyLibrary {
    id: mine

    // The liked songs, newest first: { id, title, artist, cover, duration, at }.
    property var likes: []
    // id -> true, for the hearts.
    property var liked: ({})
    // { id, name, count, cover, updated }, last changed first.
    property var playlists: []
    // id -> true: the liked songs whose file is on this computer.
    property var downloaded: ({})
    // A screen shows the downloads: they are looked at every two seconds.
    property int watchers: 0
    // One line to tell the listener ("Added to Road trip").
    signal said(string text)

    function parsed(text, otherwise) {
        try {
            return JSON.parse(text);
        } catch (e) {
            return otherwise;
        }
    }

    // A song as the library keeps one, from a card, a row or a message.
    function songOf(item) {
        const id = item.id || item.iid || "";
        const artist = item.artist !== undefined ? item.artist : (item.subtitle || "").split(" · ")[0];
        return { id: id, title: item.title || "", artist: artist || "", cover: item.cover || item.thumb || "",
                 duration: item.duration || item.seconds || 0 };
    }

    function isLiked(id) {
        return liked[id] === true;
    }

    function toggle(item) {
        const song = songOf(item);
        if (song.id.length === 0)
            return;
        const now = toggleLike(JSON.stringify(song));
        said(now ? (downloadLikes && offlineSupported ? "Liked. It downloads to play without a connection" : "Added to Liked songs")
                 : "Removed from Liked songs");
    }

    function addTo(playlist, item) {
        const added = addToPlaylist(playlist.id, JSON.stringify(songOf(item)));
        said(added ? "Added to " + playlist.name : "Already in " + playlist.name);
    }

    function newPlaylist(name, items) {
        const songs = (items || []).map(songOf);
        const id = createPlaylist(name, JSON.stringify(songs));
        said("Made " + (name.trim().length > 0 ? name.trim() : "New playlist"));
        return id;
    }

    function tracksOf(id) {
        const found = parsed(playlist(id), null);
        return found ? found.tracks : [];
    }

    onLikesJsonChanged: {
        const list = parsed(likesJson, []);
        const set = {};
        for (const song of list)
            set[song.id] = true;
        likes = list;
        liked = set;
    }
    onPlaylistsJsonChanged: playlists = parsed(playlistsJson, [])
    onDownloadedJsonChanged: {
        const set = {};
        for (const id of parsed(downloadedJson, []))
            set[id] = true;
        downloaded = set;
    }

    property Timer watch: Timer {
        interval: 2000
        repeat: true
        triggeredOnStart: true
        running: mine.watchers > 0
        onTriggered: mine.poll()
    }
}
