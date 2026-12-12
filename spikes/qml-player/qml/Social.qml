import QtQuick
import org.kinora.spike as Kinora

// The social side of the Kinora account, for every screen: who the listener
// is to others (their profile), who waits to follow them, what friends play,
// and the calls behind it all (spikes/backend/docs/social.md). The screens
// keep their own lists; this keeps what several of them share.
Kinora.KinoraApi {
    id: social

    // The Kinora account (ConnectController): signed in or not, the socket.
    required property var connect
    // Friends and messages are on (Settings). Off: nothing here asks the
    // server anything, and what the socket says is left alone.
    property bool on: true
    readonly property bool signedIn: on && connect.available && connect.signedIn
    // The Friends section was opened once: its lists are asked for from then
    // on (before, only the listener's card and the counts on the rail are).
    property bool wanted: false
    // The window is on screen: only then is anything asked for again on a timer.
    property bool seen: true

    // The listener's own card: UserCard & { share_listening }; null until known.
    property var me: null
    // People who asked to follow (UserCard each).
    property var requests: []
    // What friends play: { user, track, playing, at } each, the ones playing first.
    property var friendsNow: []
    // (UserCard & { reason }) each.
    property var suggested: []
    // { messages, requests, follow_requests }
    property var unread: ({ messages: 0, requests: 0, follow_requests: 0 })
    // The first answers are in.
    property bool loaded: false
    // The last look could not reach the server.
    property bool unreachable: false

    // One line to tell the listener.
    signal said(string text)
    // Someone's card changed (followed, blocked...): open screens look again.
    signal touched(string name)
    // The socket's news about messages, for the screens that show them.
    signal messageArrived(var message, var conversation)
    signal messagesRead(string conversation, var upto)
    // Everything is being asked for again (signed in, the socket came back).
    signal refreshed()

    property var waiting: ({})

    function send(method, path, body, done) {
        if (!on) {
            if (done)
                done(false, null, 0);
            return;
        }
        const ticket = request(method, path, body === undefined || body === null ? "" : JSON.stringify(body));
        if (done)
            waiting[ticket] = done;
    }
    function get(path, done) { send("GET", path, null, done); }
    function post(path, body, done) { send("POST", path, body, done); }
    function patch(path, body, done) { send("PATCH", path, body, done); }
    function del(path, done) { send("DELETE", path, null, done); }

    onAnswered: (ticket, status, body) => {
        const done = waiting[ticket];
        delete waiting[ticket];
        if (!done)
            return;
        let data = null;
        try {
            data = JSON.parse(body);
        } catch (e) {}
        done(status >= 200 && status < 300, data, status);
    }

    // Why a call did not work, in a line.
    function why(status, data) {
        if (status === 0)
            return "Can’t reach Kinora. Check the connection and try again.";
        if (status === 401)
            return "Sign in to Kinora first.";
        if (status === 429)
            return "That’s a lot at once. Try again in a while.";
        const told = data && data.message ? String(data.message) : "";
        return told.length > 0 ? told.charAt(0).toUpperCase() + told.slice(1) + (/[.!?]$/.test(told) ? "" : ".") : "Kinora answered with an error (" + status + ").";
    }

    // What to call someone: the name they show, else their account's.
    function shown(user) {
        return user ? (user.display && user.display.length > 0 ? user.display : user.name) : "";
    }

    // "12 min ago", for the last thing someone played.
    function ago(at) {
        const minutes = Math.max(0, Math.round((Date.now() - at) / 60000));
        if (minutes < 1)
            return "just now";
        if (minutes < 60)
            return minutes + " min ago";
        const hours = Math.round(minutes / 60);
        if (hours < 24)
            return hours + " h ago";
        const days = Math.round(hours / 24);
        return days === 1 ? "yesterday" : days + " days ago";
    }

    // A song as the server takes one: these fields, an https cover or none
    // (a profile song with anything else is refused).
    function tidy(song) {
        const cover = song.cover && song.cover.indexOf("https://") === 0 && song.cover.length <= 500 ? song.cover : null;
        return { id: song.id, title: String(song.title || "").slice(0, 200), artist: String(song.artist || song.subtitle || "").slice(0, 200), cover: cover,
                 duration: song.duration > 0 ? song.duration : (song.seconds > 0 ? song.seconds : null) };
    }

    function user(name) {
        return "/v1/users/" + encodeURIComponent(name);
    }

    // ------------------------------------------------------------- looking
    property double lastLook: 0
    function refresh() {
        if (!signedIn)
            return;
        lastLook = Date.now();
        refreshed();
        get("/v1/me/profile", (ok, data, status) => {
            unreachable = status === 0;
            if (ok) {
                me = data;
                loaded = true;
            }
        });
        get("/v1/me/unread", (ok, data) => { if (ok) unread = data; });
        if (wanted)
            refreshLists();
    }
    function refreshLists() {
        refreshRequests();
        refreshNow();
        get("/v1/users/suggested", (ok, data) => { if (ok) suggested = data; });
    }
    // The Friends section is on screen for the first time.
    function want() {
        if (wanted)
            return;
        wanted = true;
        if (signedIn)
            refreshLists();
    }
    function refreshRequests() {
        if (wanted)
            get("/v1/me/requests", (ok, data) => { if (ok) requests = data; });
    }
    function refreshNow() {
        if (wanted)
            get("/v1/me/friends/now", (ok, data) => { if (ok) friendsNow = data; });
    }

    function forget() {
        me = null;
        requests = [];
        friendsNow = [];
        suggested = [];
        unread = { messages: 0, requests: 0, follow_requests: 0 };
        loaded = false;
        waiting = {};
    }

    // --------------------------------------------------------------- doing
    // Follows, asks to follow, unfollows or takes the request back. `done(rel)`.
    function follow(person, done) {
        post(user(person.name) + "/follow", null, (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            if (data.following === "requested")
                said("Asked to follow " + shown(person));
            after(person.name, done, data.following);
        });
    }
    function unfollow(person, done) {
        del(user(person.name) + "/follow", (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            after(person.name, done, "none");
        });
    }
    function after(name, done, following) {
        if (done)
            done(following);
        touched(name);
        refreshNow();
        get("/v1/users/suggested", (ok, data) => { if (ok) suggested = data; });
        get("/v1/me/profile", (ok, data) => { if (ok) me = data; });
    }
    function answer(person, accept) {
        const done = (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            requests = requests.filter(r => r.name !== person.name);
            get("/v1/me/unread", (ok2, data2) => { if (ok2) unread = data2; });
            get("/v1/me/profile", (ok2, data2) => { if (ok2) me = data2; });
            touched(person.name);
            if (accept)
                said(shown(person) + " follows you now");
        };
        if (accept)
            post("/v1/me/requests/" + encodeURIComponent(person.name) + "/accept", null, done);
        else
            del("/v1/me/requests/" + encodeURIComponent(person.name), done);
    }
    function removeFollower(person) {
        del("/v1/me/followers/" + encodeURIComponent(person.name), (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            said(shown(person) + " no longer follows you");
            after(person.name, null, "");
        });
    }
    function block(person, done) {
        post(user(person.name) + "/block", null, (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            said(shown(person) + " is blocked");
            after(person.name, done, "none");
        });
    }
    function unblock(person, done) {
        del(user(person.name) + "/block", (ok, data, status) => {
            if (!ok)
                return said(why(status, data));
            said(shown(person) + " is unblocked");
            after(person.name, done, "none");
        });
    }
    function report(person, reason) {
        post(user(person.name) + "/report", { reason: reason.slice(0, 500) }, (ok, data, status) => said(ok ? "Thanks. We’ll take a look." : why(status, data)));
    }
    // Changes the listener's own profile: { display?, bio?, public?, share_listening?, profile_song? }.
    function saveProfile(change, done) {
        patch("/v1/me/profile", change, (ok, data, status) => {
            if (ok) {
                me = data;
                touched(data.name);
                // (Going public lets in everyone who was waiting.)
                refreshRequests();
                get("/v1/me/unread", (ok2, data2) => { if (ok2) unread = data2; });
            } else {
                said(why(status, data));
            }
            if (done)
                done(ok);
        });
    }
    // What plays here, for the friends who may see it (null: nothing).
    function tellNow(track, playing) {
        if (signedIn && loaded && me && me.share_listening !== false)
            post("/v1/me/now", { track: track ? tidy(track) : null, playing: playing }, null);
    }

    // ------------------------------------------------------ what is pushed
    onPushed: event => {
        let e = null;
        try {
            e = JSON.parse(event);
        } catch (err) {
            return;
        }
        if (!signedIn)
            return;
        if (e.t === "unread") {
            unread = { messages: e.messages || 0, requests: e.requests || 0, follow_requests: e.follow_requests || 0 };
        } else if (e.t === "follow" && e.user) {
            said(shown(e.user) + (e.requested ? " asked to follow you" : " started following you"));
            refreshRequests();
            touched(e.user.name);
            get("/v1/me/profile", (ok, data) => { if (ok) me = data; });
        } else if (e.t === "accepted" && e.user) {
            said(shown(e.user) + " accepted your follow request");
            touched(e.user.name);
            refreshNow();
        } else if (e.t === "now" && e.user && wanted) {
            const others = friendsNow.filter(n => n.user.id !== e.user.id);
            friendsNow = e.now ? [Object.assign({ user: e.user }, e.now)].concat(others) : others;
        } else if (e.t === "message" && e.message) {
            messageArrived(e.message, e.conversation || null);
        } else if (e.t === "read") {
            messagesRead(e.conversation, e.upto);
        }
    }

    onSignedInChanged: {
        forget();
        refresh();
    }
    // (Signed in already while this was made: asked for then.)
    Component.onCompleted: if (lastLook === 0) refresh()

    // The socket came back: what was missed is asked for.
    property Connections account: Connections {
        target: social.connect
        function onLiveChanged() {
            // (Not at the start, when everything was just asked for.)
            if (social.connect.live && Date.now() - social.lastLook > 10000)
                social.refresh();
        }
    }
}
