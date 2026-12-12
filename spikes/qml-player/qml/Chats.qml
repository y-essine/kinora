import QtQuick

// The listener's conversations, for the Messages section and for "Send to a
// friend": the inbox, the message requests, and the sending of a message
// (spikes/backend/docs/social.md, "Messages").
QtObject {
    id: chats

    required property var social

    // Conversation each: { id, with: UserCard, last: Message|null, unread, request, seen }.
    property var inbox: []
    property var requests: []
    property bool loaded: false
    property bool unreachable: false
    // Messages (or "Send to a friend") was opened once: the lists are asked for from then on.
    property bool wanted: false
    function want() {
        if (wanted)
            return;
        wanted = true;
        refresh();
    }
    // A message came in (or went out from another device), for an open chat.
    signal arrived(var message)
    // The other side read up to there.
    signal seen(string conversation, var upto)

    function refresh() {
        if (!social.signedIn || !wanted)
            return;
        social.get("/v1/conversations?requests=0", (ok, data, status) => {
            unreachable = status === 0;
            if (ok) {
                inbox = data;
                loaded = true;
            }
        });
        social.get("/v1/conversations?requests=1", (ok, data) => { if (ok) requests = data; });
    }

    function find(id) {
        return inbox.find(c => c.id === id) || requests.find(c => c.id === id) || null;
    }

    // Puts a conversation as it is now where it belongs, the newest first.
    function keep(conversation) {
        const others = list => list.filter(c => c.id !== conversation.id);
        if (conversation.request) {
            requests = [conversation].concat(others(requests));
            inbox = others(inbox);
        } else {
            inbox = [conversation].concat(others(inbox));
            requests = others(requests);
        }
    }
    function drop(id) {
        inbox = inbox.filter(c => c.id !== id);
        requests = requests.filter(c => c.id !== id);
    }
    function change(id, fields) {
        const turn = list => list.map(c => c.id === id ? Object.assign({}, c, fields) : c);
        inbox = turn(inbox);
        requests = turn(requests);
    }

    // The conversation with someone, made when there is none: `done(conversation|null)`.
    function withUser(name, done) {
        social.post("/v1/conversations", { to: name }, (ok, data, status) => {
            if (!ok)
                social.said(status === 404 ? "You can’t message this account." : social.why(status, data));
            done(ok ? data : null);
        });
    }

    // Sends text, a song, or both: `done(message|null, why)`.
    function send(conversation, text, track, done) {
        const body = {};
        if (text && text.length > 0)
            body.text = text;
        if (track)
            body.track = social.tidy(track);
        social.post("/v1/conversations/" + conversation + "/messages", body, (ok, data, status) => {
            if (ok) {
                const known = find(conversation);
                if (known)
                    keep(Object.assign({}, known, { last: data, request: false }));
                else
                    refresh();
            }
            done(ok ? data : null, ok ? "" : (status === 403 ? "They aren’t taking messages from you." : social.why(status, data)));
        });
    }

    // Sends a song to someone by name, from a song's menu.
    function sendSong(person, song, done) {
        withUser(person.name, conversation => {
            if (!conversation)
                return done(false);
            send(conversation.id, "", song, (message, why) => {
                social.said(message ? "Sent to " + social.shown(person) : why);
                done(message !== null);
            });
        });
    }

    function read(conversation, upto) {
        const known = find(conversation);
        if (!known || known.request || known.unread === 0)
            return;
        change(conversation, { unread: 0 });
        social.post("/v1/conversations/" + conversation + "/read", { upto: upto }, null);
    }
    function accept(conversation, done) {
        social.post("/v1/conversations/" + conversation + "/accept", null, (ok, data, status) => {
            if (!ok)
                social.said(social.why(status, data));
            else
                refresh();
            if (done)
                done(ok);
        });
    }
    function remove(conversation, done) {
        social.del("/v1/conversations/" + conversation, (ok, data, status) => {
            if (!ok)
                social.said(social.why(status, data));
            else
                drop(conversation);
            if (done)
                done(ok);
        });
    }

    // What a conversation's row says under the name.
    function preview(conversation, me) {
        const last = conversation.last;
        if (!last)
            return "";
        const own = me && last.author === me.id;
        if (last.track)
            return (own ? "You sent " : "Sent ") + last.track.title;
        return (own ? "You: " : "") + (last.text || "");
    }

    // "14:05" today, "Tue" this week, "3 Dec" before.
    function when(at) {
        const then = new Date(at);
        const now = new Date();
        if (then.toDateString() === now.toDateString())
            return then.toLocaleTimeString(Qt.locale(), "HH:mm");
        if (now - then < 6 * 86400000)
            return then.toLocaleDateString(Qt.locale(), "ddd");
        return then.toLocaleDateString(Qt.locale(), "d MMM");
    }

    property Connections news: Connections {
        target: chats.social
        function onMessageArrived(message, conversation) {
            if (conversation)
                chats.keep(conversation);
            else
                chats.refresh();
            chats.arrived(message);
            // (Its sound, toast and badge come from here even before Messages was opened.)
        }
        function onMessagesRead(conversation, upto) {
            chats.change(conversation, { seen: upto });
            chats.seen(conversation, upto);
        }
        function onSignedInChanged() {
            chats.inbox = [];
            chats.requests = [];
            chats.loaded = false;
        }
        // (Signed in, or the socket is back: whatever was missed is asked for with the rest.)
        function onRefreshed() {
            chats.refresh();
        }
        // (Someone blocked, followed, accepted: the lists may have moved.)
        function onTouched(name) {
            chats.refresh();
        }
    }
}
