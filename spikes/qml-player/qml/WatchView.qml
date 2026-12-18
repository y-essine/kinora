import QtQuick
import QtCore
import org.kinora.spike as Kinora

// Watch mode: YouTube's videos, with a Home of their own (what was left
// unfinished, the subscriptions, what is recommended), a search, and a
// player made for watching. It is built the first time the mode is opened;
// a session that only plays music never makes it.
//
// Two pages: browsing (the rail, Home, search, a channel or a playlist) and
// the player. The video itself is one thing that moves between them: large
// on the player's page, a small card in the corner while browsing, the whole
// window in fullscreen.
Item {
    id: view

    required property var dj
    // The Kinora account's devices (Kinora Connect): "Continue from <device>".
    property var connect: null
    // What Settings › Watch keeps (the window's): `sponsorSkip`, `sponsorAsk`,
    // `hideShorts`, `hideWatched`, `dearrow`, `offlineQuality`, `offlineLimit`.
    property var options: null
    // On screen: the mode is Watch and the window is seen.
    property bool active: true
    // A sheet lies over the window (Settings): the keys are not ours.
    property bool blocked: false
    // The window fills the screen.
    property bool fullscreen: false
    signal modeRequested(string mode)
    signal settingsRequested()
    signal fullscreenRequested(bool on)
    // A video starts to sound: the music has to stop.
    signal soundTaken()

    // "home", "subs", "history", or "offline" (the saved videos, from Home's shelf).
    property string section: "home"
    // "browse" or "player".
    property string page: "browse"
    // The video in the player: { vid, title, channel, channelId, thumb, seconds, views, age, live }.
    property var current: null
    readonly property bool hasVideo: current !== null
    // A playlist that plays as a queue, and where it is.
    property var queue: []
    property int queueAt: -1
    property string queueTitle
    // What played before in this session, to go back to.
    property var played: []

    // The open videos, three at most, as tabs over the player. One plays in
    // the player (`mainKey`); in a split another plays beside it (`sideKey`);
    // the rest are put away: no decoder, only where they were and the
    // picture they were left on. Each: { key, clip, position (-1: where it
    // was last left), playing, height (picked for it; 0: none), queue,
    // queueAt, queueTitle, played, frame }.
    property var tabs: []
    property string mainKey: ""
    property string sideKey: ""
    property int tabSeq: 0
    readonly property int maxTabs: 3
    // What was closed, the latest last (Ctrl+T).
    property var closedTabs: []
    // The pictures tabs were left on, by key (kept alive here).
    property var frames: ({})
    // A tab is being put away (its picture is taken first).
    property var afterFreeze: null
    // A tab is dragged: which, and where the pointer is (in this view).
    property string dragKey: ""
    property point dragAt: Qt.point(0, 0)

    // Two videos side by side. (Not in Light: two decoders at once.)
    readonly property bool canSplit: !Theme.lite
    onCanSplitChanged: if (!canSplit && split) endSplit()
    readonly property bool split: sideKey.length > 0
    readonly property bool splitShown: split && page === "player"
    // The main video is on the right.
    property bool flipped: false
    // Which half the keys act on, and which one is heard: "main" or "side".
    // The sound follows the pointer unless it is locked to a half.
    property string focusSide: "main"
    property string audioSide: "main"
    property bool audioLock: false
    property bool sideResume: false
    readonly property string activeKey: splitShown && focusSide === "side" ? sideKey : mainKey
    // The player the keys act on.
    readonly property var deckNow: splitShown && focusSide === "side" ? sidePane : stage

    // SponsorBlock: skip what is not the video (Settings › Watch; KQ_WATCH_SPONSOR=off|ask|on says so instead).
    readonly property string sponsorEnv: dj.env("KQ_WATCH_SPONSOR")
    readonly property bool sponsorOn: sponsorEnv.length > 0 ? sponsorEnv !== "off" : (options ? options.sponsorSkip : true)
    readonly property bool sponsorAsk: sponsorEnv.length > 0 ? sponsorEnv === "ask" : (options ? options.sponsorAsk : false)
    // The segments of the videos that were opened: { id: [{ start, end, category }] }.
    property var sponsorMap: ({})
    property var sponsorAsked: ({})

    // Videos saved to this computer ("Save offline"): all that the
    // controller says of them, and by video: { state ("queued", "downloading",
    // "done", "failed"), progress, line, size, ... }.
    property var offlineAll: ({ list: [], bytes: 0, size: "", count: 0, watched: 0, waiting: "", folder: "" })
    property var offline: ({})
    // Without a connection Home shows the saved videos alone.
    readonly property bool online: watch.online

    // Feed switches (Settings › Watch). Shorts stay out unless it says otherwise.
    readonly property bool hideShorts: options ? options.hideShorts !== false : true
    readonly property bool hideWatched: options ? options.hideWatched === true : false
    // DeArrow's titles in place of YouTube's: { id: title }; "Show original
    // title" holds for a video until the app closes.
    readonly property bool dearrow: options ? options.dearrow === true : false
    property var titles: ({})
    property var originals: ({})

    // The sleep timer: "" (off), "end" (the end of this video) or minutes;
    // `sleepAt` is when it pauses, `fade` how loud the last seconds are.
    property string sleepKind: ""
    property real sleepAt: 0
    property real sleepLeft: 0
    property real fade: 1
    // Space is held down (a short press plays or pauses, a long one is 2×).
    property bool spaceDown: false

    // A video another device of the account has, or had in the last 12 hours,
    // with `now`: where it is by now. Null when there is none to offer.
    property real clock: Date.now()
    readonly property var watchOffer: offerAt(clock)
    // What the player loads, and the video's page, once they are there.
    property var play: ({})
    property var details: ({})
    readonly property var chapters: (details.chapters && details.chapters.length > 0) ? details.chapters : (play.chapters || [])
    readonly property var upNext: details.next ? details.next.map(norm) : []
    readonly property string description: details.description || play.description || ""

    // The video fills the window's width (T), or the whole view (fullscreen).
    property bool theater: prefs.theater
    property bool fakeFull: false
    readonly property bool immersive: (fullscreen || fakeFull) && page === "player" && hasVideo
    readonly property bool watching: page === "player" && hasVideo

    readonly property bool typing: field.typing || stage.typing || sidePane.typing
    readonly property bool keysOn: active && !blocked && !typing
    // A channel or a playlist is open over the section.
    readonly property bool paging: watch.pageState !== "idle"
    property string query: ""
    readonly property bool searching: query.length >= 2 && !paging

    readonly property bool railWide: width >= 1180
    readonly property real railWidth: page === "browse" ? rail.implicitWidth : 0
    readonly property real stageWidth: width - railWidth
    readonly property real gutter: stageWidth < 720 ? 16 : 24
    readonly property real gap: stageWidth < 720 ? 12 : 16
    readonly property real barHeight: stageWidth < 720 ? 62 : 72
    // Cards are at least 260 wide: a video's picture wants the room.
    readonly property int columns: Math.max(1, Math.floor((stageWidth - gutter * 2 + gap) / (260 + gap)))
    readonly property real side: Math.floor((stageWidth - gutter * 2 - (columns - 1) * gap) / columns)
    readonly property real cardHeight: Math.round(side * 9 / 16) + 10 + 40 + 4 + 18 + 18
    // How much of each watched video was seen: { id: 0..1 }.
    property var progress: ({})
    readonly property alias controller: watch
    // The video and what is remembered of how it is watched.
    readonly property alias deck: stage
    // The second player of a split.
    readonly property alias sideDeck: sidePane
    readonly property alias saved: prefs

    // ------------------------------------------------------------- helpers
    function rows(json) {
        try {
            const parsed = JSON.parse(json);
            return Array.isArray(parsed) ? parsed : [];
        } catch (e) {
            return [];
        }
    }

    function thing(json) {
        try {
            const parsed = JSON.parse(json);
            return parsed && typeof parsed === "object" ? parsed : {};
        } catch (e) {
            return {};
        }
    }

    // A clip as the lists keep it (a list model takes no null and no "id").
    function norm(c) {
        return { vid: c.id || c.vid || "", title: c.title || "", channel: c.channel || "", channelId: c.channel_id || c.channelId || "", thumb: c.thumb || "",
                 seconds: c.seconds || 0, views: c.views === null || c.views === undefined ? -1 : c.views, age: c.age || "", live: c.live === true,
                 position: c.position || 0 };
    }

    function fill(model, list) {
        model.clear();
        if (list.length > 0)
            model.append(list.map(norm));
    }

    function count(n) {
        if (n >= 1e9)
            return (n / 1e9).toFixed(n >= 1e10 ? 0 : 1).replace(/\.0$/, "") + "B";
        if (n >= 1e6)
            return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1).replace(/\.0$/, "") + "M";
        if (n >= 1e3)
            return (n / 1e3).toFixed(n >= 1e4 ? 0 : 1).replace(/\.0$/, "") + "K";
        return String(n);
    }

    // "1.2M views · 3 days ago".
    function about(c) {
        const parts = [];
        if (c.live)
            parts.push("Live now");
        if (c.views >= 0)
            parts.push(count(c.views) + (c.live ? " watching" : (c.views === 1 ? " view" : " views")));
        if (c.age && !c.live)
            parts.push(c.age);
        return parts.join(" · ");
    }

    function say(text) {
        notice.say(text);
    }

    // ------------------------------------------------ saved to this computer
    function takeOffline() {
        const all = thing(watch.offlineJson);
        if (!Array.isArray(all.list))
            return;
        const by = {};
        for (const saved of all.list)
            by[saved.id] = saved;
        offlineAll = all;
        offline = by;
    }

    function clipJson(c) {
        return JSON.stringify({ id: c.vid, title: c.title, channel: c.channel, channel_id: c.channelId, thumb: c.thumb, seconds: c.seconds,
                                views: c.views >= 0 ? c.views : null, age: c.age, live: c.live });
    }

    function saveOffline(c) {
        if (!c || !c.vid)
            return;
        // (Its own picture, not a copy on this disk from an earlier save.)
        watch.saveOffline(clipJson(c), options ? options.offlineQuality : 0, options ? options.offlineLimit : 0, prefs.captions ? prefs.captionLang : "");
    }

    // A video's offline rows, the same in its card's menu and in the player's:
    // "Save offline" until it is saved; then "Cancel download" while it
    // comes, "Remove download" once it is here, and "Retry" when it failed.
    function offlineEntries(c) {
        if (!c || !c.vid || c.live)
            return [];
        const saved = offline[c.vid];
        if (!saved)
            return [{ icon: "download", label: "Save offline", note: "", act: () => view.saveOffline(c) }];
        const rows = [];
        if (saved.state === "failed")
            rows.push({ icon: "refresh", label: "Retry download", note: saved.line, act: () => watch.retryOffline(c.vid) });
        rows.push({ icon: "trash", grave: true, note: saved.state === "failed" ? "" : saved.line,
                    label: saved.state === "queued" || saved.state === "downloading" ? "Cancel download" : "Remove download",
                    act: () => watch.removeOffline(c.vid) });
        return rows;
    }

    // ---------------------------------------------------------------- titles
    // A video's title as shown: DeArrow's when it is on and has one.
    function titleOf(c) {
        if (!c)
            return "";
        const other = dearrow && !originals[c.vid] ? titles[c.vid] : undefined;
        return other || c.title || "";
    }

    function hasOtherTitle(c) {
        return dearrow && c && titles[c.vid] !== undefined && titles[c.vid] !== c.title;
    }

    function toggleOriginal(vid) {
        const now = Object.assign({}, originals);
        if (now[vid])
            delete now[vid];
        else
            now[vid] = true;
        originals = now;
    }

    function titleEntries(c) {
        if (!hasOtherTitle(c))
            return [];
        return [{ icon: "title", label: originals[c.vid] ? "Show DeArrow title" : "Show original title", note: "", act: () => view.toggleOriginal(c.vid) }];
    }

    // ------------------------------------------------- speed, by channel
    // The speed a channel's videos were last watched at (1 when none was picked).
    function speedFor(channelId) {
        const kept = channelId ? thing(prefs.channelSpeeds)[channelId] : undefined;
        return kept > 0 ? kept : 1;
    }

    function keepSpeed(channelId, value) {
        if (!channelId)
            return;
        const all = thing(prefs.channelSpeeds);
        if (value === 1)
            delete all[channelId];
        else
            all[channelId] = value;
        // (The latest two hundred channels: a list that never grows for ever.)
        const ids = Object.keys(all);
        for (const old of ids.slice(0, Math.max(0, ids.length - 200)))
            delete all[old];
        prefs.channelSpeeds = JSON.stringify(all);
    }

    // Where "Save this frame" writes (KQ_PICTURES says so instead, in development).
    readonly property string picturesDir: dj.env("KQ_PICTURES").length > 0 ? dj.env("KQ_PICTURES")
        : String(StandardPaths.writableLocation(StandardPaths.PicturesLocation)).replace(/^file:\/\//, "")

    function applyOptions() {
        watch.options(hideShorts, hideWatched, dearrow, sponsorOn);
    }
    onHideShortsChanged: applyOptions()
    onHideWatchedChanged: applyOptions()
    onDearrowChanged: applyOptions()
    onSponsorOnChanged: applyOptions()

    // ------------------------------------------------------------- the link
    // The link to the video that plays, at this moment once it is under way.
    function copyLink(fromStart, deck, clip) {
        const of = clip || current;
        if (!of)
            return;
        const at = Math.floor((deck || stage).position);
        const moment = !fromStart && at > 10;
        clipboard.text = "https://youtu.be/" + of.vid + (moment ? "?t=" + at + "s" : "");
        clipboard.selectAll();
        clipboard.copy();
        say(moment ? "Link copied, at " + Theme.clock(at) : "Link copied");
    }

    // ------------------------------------------------------ the sleep timer
    // "" turns it off; "end" pauses at the end of the video; else minutes.
    function setSleep(kind) {
        sleepKind = kind;
        fade = 1;
        sleepAt = kind.length > 0 && kind !== "end" ? Date.now() + Number(kind) * 60000 : 0;
        sleepLeft = sleepAt > 0 ? Number(kind) * 60 : 0;
        if (kind.length > 0)
            say(kind === "end" ? "Pauses at the end of this video" : "Pauses in " + kind + " minutes");
    }

    readonly property string sleepWord: sleepKind.length === 0 ? "Off" : (sleepKind === "end" ? "End of video" : Math.max(1, Math.ceil(sleepLeft / 60)) + " min left")

    // The time is up: the sound is down already; everything pauses.
    function fallAsleep() {
        sleepKind = "";
        sleepAt = 0;
        stage.stay = true;
        stage.setPlaying(false);
        if (split)
            sidePane.setPlaying(false);
        fade = 1;
        say("Sleep timer: paused");
    }

    // ------------------------------------------------------ hold for 2×
    // Space went down: a long press is 2× until it comes up, a short one plays or pauses.
    function spacePressed() {
        view.forceActiveFocus();
        spaceDown = true;
        spaceHold.restart();
    }

    function spaceReleased() {
        if (!spaceDown)
            return;
        spaceDown = false;
        spaceHold.stop();
        if (deckNow.holding)
            deckNow.hold(false);
        else
            deckNow.toggle();
    }

    // --------------------------------------------------- sponsor segments
    function askSegments(vid) {
        if (!vid || sponsorAsked[vid])
            return;
        sponsorAsked[vid] = true;
        watch.segmentsFor(vid);
    }

    // -------------------------------------------- from another device
    function offerAt(time) {
        if (!connect || !connect.watchJson || connect.watchJson.length === 0)
            return null;
        const o = thing(connect.watchJson);
        // (Offered for twelve hours after that device left with it.)
        if (!o.id || o.key === prefs.continueHidden || (o.left > 0 && time - o.left > 12 * 3600 * 1000))
            return null;
        if (tabs.some(t => t.clip.vid === o.id))
            return null;
        // It went on playing until now, or until that device left.
        const until = o.left > 0 ? Math.min(time, o.left) : time;
        const now = Math.max(0, o.position + (o.paused ? 0 : Math.max(0, until - o.at) / 1000));
        // (Finished there: nothing to go on with.)
        if (o.duration > 0 && now >= o.duration - 10)
            return null;
        return Object.assign({}, o, { now: now });
    }

    function continueFrom(key) {
        const o = offerAt(Date.now());
        if (o === null || o.key !== key)
            return;
        open({ vid: o.id, title: o.title, channel: o.channel, channelId: "", thumb: o.thumb, seconds: o.duration, views: -1, age: "", live: false }, false, o.now);
    }

    function hideOffer(key) {
        prefs.continueHidden = key;
    }

    // ----------------------------------------------------------------- tabs
    function tabIndex(key) {
        for (let i = 0; i < tabs.length; i++) {
            if (tabs[i].key === key)
                return i;
        }
        return -1;
    }

    function tabOf(key) {
        const at = tabIndex(key);
        return at >= 0 ? tabs[at] : null;
    }

    function patchTab(key, change) {
        const at = tabIndex(key);
        if (at < 0)
            return;
        const list = tabs.slice();
        list[at] = Object.assign({}, list[at], change);
        tabs = list;
    }

    function newTab(c, more) {
        tabSeq += 1;
        return Object.assign({ key: "t" + tabSeq, clip: c, position: -1, playing: true, height: 0, queue: [], queueAt: -1, queueTitle: "", played: [], frame: "" }, more || {});
    }

    // What the player has of its tab goes into the tab.
    function stashMain() {
        if (mainKey.length > 0 && current !== null)
            patchTab(mainKey, Object.assign(stage.snapshot(), { queue: queue, queueAt: queueAt, queueTitle: queueTitle, played: played }));
    }

    // Takes the picture a player shows, for its tab, then goes on with `then`.
    function freeze(deck, key, then) {
        afterFreeze = result => {
            if (result) {
                const kept = Object.assign({}, frames);
                kept[key] = result;
                frames = kept;
                patchTab(key, { frame: String(result.url) });
            }
            then();
        };
        late.restart();
        deck.grab(result => view.frozen(result));
    }

    function frozen(result) {
        const then = afterFreeze;
        if (then === null)
            return;
        afterFreeze = null;
        late.stop();
        then(result);
    }

    // A tab's video goes into the player, where the tab left it.
    function promote(key) {
        const t = tabOf(key);
        if (t === null)
            return;
        mainKey = key;
        queue = t.queue;
        queueAt = t.queueAt;
        queueTitle = t.queueTitle;
        played = t.played;
        load(t.clip, t.position, t.playing, t.height);
        stage.frozen = t.frame;
    }

    function switchTab(key) {
        if (key === mainKey || tabIndex(key) < 0 || afterFreeze !== null)
            return;
        page = "player";
        if (key === sideKey) {
            focusSide = "side";
            return;
        }
        stage.remember(true);
        stashMain();
        // (One decoder: the video that leaves is closed, its picture kept.)
        freeze(stage, mainKey, () => {
            promote(key);
            focusSide = "main";
        });
    }

    function cycleTab(step) {
        if (tabs.length < 2)
            return;
        const at = tabIndex(activeKey);
        const to = tabs[(at + step + tabs.length) % tabs.length].key;
        if (to === mainKey) {
            page = "player";
            focusSide = "main";
        } else {
            switchTab(to);
        }
    }

    // Opens a clip in a tab of its own, put away until it is switched to.
    function openInTab(c) {
        if (!c || !c.vid)
            return "";
        if (current === null) {
            open(c);
            return mainKey;
        }
        const had = tabs.find(t => t.clip.vid === c.vid);
        if (had) {
            say("Already open in a tab");
            return had.key;
        }
        if (tabs.length >= maxTabs) {
            say("Three tabs at most. Close one first (Ctrl+W)");
            return "";
        }
        const t = newTab(c);
        tabs = tabs.concat([t]);
        if (!c.live)
            watch.warm(c.vid);
        say("Opened in a new tab");
        return t.key;
    }

    function forgetTab(key) {
        const t = tabOf(key);
        if (t === null)
            return;
        closedTabs = closedTabs.filter(c => c.clip.vid !== t.clip.vid).concat([Object.assign({}, t, { frame: "" })]).slice(-10);
        tabs = tabs.filter(other => other.key !== key);
        if (frames[key]) {
            const kept = Object.assign({}, frames);
            delete kept[key];
            frames = kept;
        }
    }

    function closeTab(key) {
        const at = tabIndex(key);
        if (at < 0 || afterFreeze !== null)
            return;
        if (key === sideKey) {
            endSplit(() => forgetTab(key));
        } else if (key !== mainKey) {
            forgetTab(key);
        } else if (split) {
            // The other half takes the whole view.
            const other = sideKey;
            stage.remember(true);
            stashMain();
            endSplit(() => {
                forgetTab(key);
                promote(other);
            });
        } else if (tabs.length === 1) {
            close();
        } else {
            const next = tabs[at + 1 < tabs.length ? at + 1 : at - 1].key;
            stage.remember(true);
            stashMain();
            forgetTab(key);
            promote(next);
        }
    }

    function closeOtherTabs(key) {
        const others = tabs.filter(t => t.key !== key).map(t => t.key);
        const rest = () => {
            for (const other of others) {
                if (other !== mainKey)
                    forgetTab(other);
            }
            if (key !== mainKey && tabIndex(key) >= 0)
                closeTab(mainKey);
        };
        if (split)
            endSplit(rest);
        else
            rest();
    }

    function reopenTab() {
        if (closedTabs.length === 0) {
            say("No closed tab to reopen");
            return;
        }
        if (tabs.length >= maxTabs) {
            say("Three tabs at most. Close one first (Ctrl+W)");
            return;
        }
        const list = closedTabs.slice();
        const was = list.pop();
        closedTabs = list;
        const had = tabs.find(t => t.clip.vid === was.clip.vid);
        if (had) {
            switchTab(had.key);
            return;
        }
        const t = newTab(was.clip, { position: was.position, height: was.height, queue: was.queue, queueAt: was.queueAt, queueTitle: was.queueTitle, played: was.played });
        tabs = tabs.concat([t]);
        if (current === null)
            promote(t.key);
        else
            switchTab(t.key);
    }

    // ----------------------------------------------------------- the split
    // Puts a tab's video beside the one that plays. For the tab that plays
    // itself: it goes to the right and another tab comes in beside it.
    function splitWith(key) {
        if (!hasVideo || afterFreeze !== null)
            return;
        if (!canSplit) {
            say("Split view is off in Light mode (Settings › Performance)");
            return;
        }
        if (key === mainKey) {
            const other = tabs.find(t => t.key !== mainKey);
            if (!other) {
                say("Open a second video in a tab first (Ctrl+click it)");
                return;
            }
            if (!split)
                startSide(other.key);
            flipped = true;
            return;
        }
        if (tabIndex(key) < 0 || key === sideKey)
            return;
        const start = () => {
            flipped = false;
            startSide(key);
        };
        if (split)
            endSplit(start);
        else
            start();
    }

    function startSide(key) {
        const t = tabOf(key);
        if (t === null)
            return;
        page = "player";
        sideKey = key;
        sideView.play = ({});
        sideView.current = t.clip;
        sidePane.begin();
        if (t.position >= 0) {
            sidePane.carryOn = t.position;
            sidePane.resumeAt = t.position;
        }
        sidePane.pickedHeight = t.height > 0 ? t.height : 0;
        sidePane.frozen = t.frame;
        sidePane.ask(t.height > 0 ? t.height : prefs.quality, t.height > 0, false);
        focusSide = "main";
        audioSide = "main";
        audioLock = false;
    }

    // Back to one video: the other is put away in its tab.
    function endSplit(then) {
        if (!split) {
            if (then)
                then();
            return;
        }
        const key = sideKey;
        sidePane.remember(true);
        patchTab(key, sidePane.snapshot());
        freeze(sidePane, key, () => {
            sidePane.end();
            sideView.current = null;
            sideView.play = ({});
            sideKey = "";
            flipped = false;
            focusSide = "main";
            audioSide = "main";
            audioLock = false;
            if (then)
                then();
        });
    }

    function toggleSplit() {
        if (split) {
            endSplit();
            return;
        }
        if (tabs.length < 2) {
            say("Open a second video in a tab first (Ctrl+click it)");
            return;
        }
        splitWith(tabs[(tabIndex(mainKey) + 1) % tabs.length].key);
    }

    function swapSides() {
        flipped = !flipped;
    }

    // The sound goes to a half; `lock` keeps it there whatever the pointer does.
    function hear(side, lock) {
        audioSide = side;
        focusSide = side;
        if (lock)
            audioLock = true;
    }

    // The keys go to the other half, and the sound with them unless it is locked.
    function otherSide() {
        const to = focusSide === "side" ? "main" : "side";
        focusSide = to;
        if (!audioLock)
            audioSide = to;
    }

    function unlockAudio() {
        audioLock = false;
    }

    function toggleAudioLock() {
        if (!splitShown)
            return;
        audioLock = !audioLock;
        say(audioLock ? "The sound stays on this side" : "The sound follows the pointer");
    }

    function closeSideOf(side) {
        closeTab(side ? sideKey : mainKey);
    }

    // A half was entered by the pointer, or pressed.
    function touched(side, pressed) {
        if (!splitShown)
            return;
        if (pressed) {
            focusSide = side;
        } else if (!audioLock) {
            audioSide = side;
            focusSide = side;
        }
    }

    // The screen stays awake while either half plays.
    function awake() {
        watch.keepAwake(stage.playing || (split && sidePane.playing));
    }

    // The menu of a video's card, at the pointer.
    function menuFor(item, x, y, c) {
        const at = item.mapToItem(view, x, y);
        pointer.x = at.x;
        pointer.y = at.y;
        let entries = [{ icon: "tab-add", label: "Open in new tab", act: () => view.openInTab(c) }];
        if (hasVideo && canSplit)
            entries.push({ icon: "split", label: "Watch side by side", act: () => {
                const key = view.openInTab(c);
                if (key.length > 0 && key !== view.mainKey)
                    view.splitWith(key);
            } });
        entries.push({ icon: "play-next", label: "Play next", act: () => view.playNext(c) });
        entries = entries.concat(offlineEntries(c), titleEntries(c));
        menu.openFor(pointer, entries);
    }

    function tabMenu(item, key) {
        const t = tabOf(key);
        if (t === null)
            return;
        const at = item.mapToItem(view, 0, item.height);
        pointer.x = at.x + menu.cardWidth;
        pointer.y = at.y;
        const entries = [];
        if (split) {
            entries.push({ icon: "swap", label: "Swap sides", act: () => view.swapSides() });
            entries.push({ icon: "mini", label: "Back to one video", act: () => view.endSplit() });
        }
        if (key !== mainKey && key !== sideKey && canSplit)
            entries.push({ icon: "split", label: "Split with this video", act: () => view.splitWith(key) });
        if (key === mainKey && !split && canSplit) {
            for (const other of tabs) {
                if (other.key !== key) {
                    const to = other.key;
                    entries.push({ icon: "split", label: "Split with “" + other.clip.title + "”", act: () => view.splitWith(to) });
                }
            }
        }
        if (tabs.length > 1)
            entries.push({ icon: "close", label: "Close other tabs", act: () => view.closeOtherTabs(key) });
        entries.push({ icon: "close", label: "Close tab", act: () => view.closeTab(key) });
        menu.openFor(pointer, entries);
    }

    // A tab was dropped: on the right edge of the player it splits the view.
    readonly property bool dropReady: dragKey.length > 0 && page === "player" && dragAt.x > width - Math.max(220, stageWidth * 0.3) && dragAt.y > barHeight
    function dropTab() {
        const key = dragKey;
        const ready = dropReady;
        dragKey = "";
        if (ready)
            splitWith(key);
    }

    // ---------------------------------------------------------- navigation
    function go(key) {
        if (paging)
            watch.closePage();
        if (searching || query.length > 0)
            field.clear();
        section = key;
        page = "browse";
    }

    function focusSearch() {
        if (immersive)
            leaveFullscreen();
        page = "browse";
        field.take();
    }

    function submit() {
        const link = watch.linkOf(field.text);
        if (link.startsWith("video:")) {
            field.clear();
            open({ vid: link.slice(6), title: "", channel: "", channelId: "", thumb: "", seconds: 0, views: -1, age: "", live: false });
        } else if (link.startsWith("list:")) {
            field.clear();
            openList(link.slice(5));
        } else if (query.length >= 2) {
            wait.stop();
            if (paging)
                watch.closePage();
            watch.search(query);
        }
    }

    function openChannel(id) {
        if (!id)
            return;
        if (immersive)
            leaveFullscreen();
        page = "browse";
        watch.openChannel(id);
    }

    function openList(id) {
        page = "browse";
        watch.openPlaylist(id);
    }

    // ------------------------------------------------------------ playing
    // Plays a clip now. `keep`: the queue it belongs to goes on after it.
    // `at`: the second to start from (left out: where it was last left).
    function open(c, keep, at) {
        if (!c || !c.vid)
            return;
        // (Open in another tab already: that tab, not a second copy.)
        const had = tabs.find(t => t.clip.vid === c.vid && t.key !== mainKey);
        if (had && at === undefined) {
            if (had.key === sideKey) {
                page = "player";
                focusSide = "side";
            } else {
                switchTab(had.key);
            }
            return;
        }
        if (current !== null) {
            stage.remember(true);
            if (current.vid !== c.vid)
                played = played.concat([current]).slice(-50);
        }
        if (!keep) {
            queue = [];
            queueAt = -1;
            queueTitle = "";
        }
        load(c, at === undefined ? -1 : at, true, 0);
    }

    // Puts a clip in the player. `at`: where to start (-1: where it was last
    // left); `playing`: or paused; `height`: the quality picked for it (0: none).
    function load(c, at, playing, height) {
        // (The keys are the player's from here on, not the search field's.)
        view.forceActiveFocus();
        current = c;
        play = ({});
        details = ({});
        page = "player";
        stage.begin();
        if (at >= 0) {
            stage.carryOn = at;
            stage.resumeAt = at;
        }
        stage.wanted = playing !== false;
        stage.pickedHeight = height > 0 ? height : 0;
        stage.ask(height > 0 ? height : prefs.quality, height > 0, false);
        // (Its page is asked for once: a video that comes back to the player has it already.)
        const known = thing(watch.detailsJson);
        if (known.clip && known.clip.id === c.vid)
            details = known;
        // (The media controls say the new title while it loads.)
        stage.tell();
    }

    // Plays a list of clips as a queue, from one of them.
    function openQueue(clips, from, title) {
        if (clips.length === 0)
            return;
        queue = clips;
        queueAt = Math.max(0, Math.min(clips.length - 1, from));
        queueTitle = title;
        open(clips[queueAt], true);
    }

    function playNext(c) {
        const base = queue.length > 0 ? queue.slice() : (current !== null ? [current] : []);
        const at = queue.length > 0 ? queueAt : 0;
        base.splice(at + 1, 0, c);
        queue = base;
        queueAt = current !== null ? at : -1;
        if (queueTitle.length === 0)
            queueTitle = "Queue";
        if (current === null)
            openQueue(base, 0, queueTitle);
        else
            say("Plays next: " + c.title);
    }

    // What comes after the video that plays: the queue's next, else YouTube's
    // first suggestion that was not just watched.
    readonly property var nextClip: {
        if (queueAt >= 0 && queueAt + 1 < queue.length)
            return queue[queueAt + 1];
        const seen = played.map(c => c.vid);
        for (const c of upNext) {
            if (current && c.vid !== current.vid && seen.indexOf(c.vid) < 0)
                return c;
        }
        return upNext.length > 0 ? upNext[0] : null;
    }
    readonly property bool canGoBack: (queueAt > 0) || played.length > 0

    function next() {
        const c = nextClip;
        if (!c)
            return;
        if (queueAt >= 0 && queueAt + 1 < queue.length) {
            queueAt += 1;
            open(c, true);
        } else {
            open(c, false);
        }
    }

    function previous() {
        // Like every player: back to the start first, then to what was before.
        if (stage.position > 5) {
            stage.seekTo(0);
            return;
        }
        // (Going back is not something to go back to.)
        if (queueAt > 0) {
            queueAt -= 1;
            open(queue[queueAt], true);
            played = played.slice(0, -1);
        } else if (played.length > 0) {
            const before = played.slice();
            const c = before.pop();
            played = before;
            open(c, false);
            played = played.slice(0, -1);
        }
    }

    // Closes the player and every tab: nothing plays, nothing is fetched.
    // (Ctrl+T brings them back, the one that played first.)
    function close() {
        if (current === null)
            return;
        stage.remember(true);
        stashMain();
        if (split) {
            sidePane.remember(true);
            patchTab(sideKey, sidePane.snapshot());
            sidePane.end();
            sideView.current = null;
            sideView.play = ({});
            sideKey = "";
            flipped = false;
            focusSide = "main";
            audioSide = "main";
            audioLock = false;
        }
        const main = tabOf(mainKey);
        closedTabs = closedTabs.concat(tabs.filter(t => t.key !== mainKey), main ? [main] : []).map(t => Object.assign({}, t, { frame: "" })).slice(-10);
        tabs = [];
        mainKey = "";
        frames = ({});
        afterFreeze = null;
        leaveFullscreen();
        stage.end();
        watch.stop();
        current = null;
        play = ({});
        details = ({});
        queue = [];
        queueAt = -1;
        page = "browse";
    }

    function minimize() {
        leaveFullscreen();
        page = "browse";
    }

    function expand() {
        if (hasVideo)
            page = "player";
    }

    function toggleFullscreen() {
        if (!watching)
            return;
        fullscreenRequested(!fullscreen);
    }

    function leaveFullscreen() {
        fakeFull = false;
        if (fullscreen)
            fullscreenRequested(false);
    }

    function toggleTheater() {
        prefs.theater = !prefs.theater;
    }

    // The music starts: the video stops and gives the media keys back.
    function yieldSound() {
        stage.yield_();
        if (split)
            sidePane.yield_();
    }

    // The mode is left for Music: the video waits where it is.
    function leave() {
        leaveFullscreen();
        stage.yield_();
        if (split)
            sidePane.yield_();
    }

    // Development (live reload): where the view is, to be built again there.
    function snapshot() {
        stage.remember(true);
        stashMain();
        if (split)
            patchTab(sideKey, sidePane.snapshot());
        return { section: section, page: page, current: current, queue: queue, queueAt: queueAt, queueTitle: queueTitle, played: played,
                 playing: stage.wanted, pageJson: watch.pageJson, paging: paging, query: query,
                 tabs: tabs.map(t => Object.assign({}, t, { frame: "" })), mainKey: mainKey, sideKey: sideKey, tabSeq: tabSeq, closedTabs: closedTabs,
                 flipped: flipped, sponsorMap: sponsorMap };
    }

    function restore(was) {
        section = was.section;
        played = was.played;
        if (was.paging) {
            const shown = thing(was.pageJson);
            if (shown.kind === "list" && shown.list)
                watch.openPlaylist(shown.list.id);
            else if (shown.channel)
                watch.openChannel(shown.channel.id);
        } else if (was.query.length >= 2) {
            field.text = was.query;
            query = was.query;
            watch.search(was.query);
        }
        closedTabs = was.closedTabs || [];
        sponsorMap = was.sponsorMap || ({});
        if (was.current !== null) {
            tabs = was.tabs || [];
            tabSeq = was.tabSeq || 0;
            mainKey = was.mainKey || "";
            queue = was.queue;
            queueAt = was.queueAt;
            queueTitle = was.queueTitle;
            const mine = tabOf(mainKey);
            load(was.current, mine ? mine.position : -1, was.playing, mine ? mine.height : 0);
            if (was.sideKey && tabIndex(was.sideKey) >= 0) {
                startSide(was.sideKey);
                flipped = was.flipped === true;
            }
            if (was.page === "browse")
                page = "browse";
        }
    }

    // Escape, one step at a time.
    function stepBack() {
        if (stage.menuOpen)
            stage.closeMenu();
        else if (menu.open)
            menu.close();
        else if (immersive)
            leaveFullscreen();
        else if (splitShown)
            endSplit();
        else if (page === "player")
            minimize();
        else if (paging)
            watch.closePage();
        else if (query.length > 0)
            field.clear();
        else if (hasVideo)
            expand();
    }

    onActiveChanged: if (active) watch.open()
    // The video in the player is its tab's.
    onCurrentChanged: {
        if (current === null)
            return;
        if (tabIndex(mainKey) < 0) {
            const t = newTab(current);
            tabs = tabs.concat([t]);
            mainKey = t.key;
        } else {
            patchTab(mainKey, { clip: current });
        }
    }
    // While browsing, the second half of a split waits.
    onSplitShownChanged: {
        if (!split)
            return;
        if (!splitShown) {
            sideResume = sidePane.wanted;
            sidePane.setPlaying(false);
        } else if (sideResume) {
            sidePane.setPlaying(true);
        }
    }
    // (The view goes, in development on a live reload: the media controls are not its any more.)
    Component.onDestruction: watch.sessionEnd()
    // (Space comes up: see `spacePressed`. A key that repeats is still down.)
    Keys.onReleased: event => {
        if (event.key === Qt.Key_Space && !event.isAutoRepeat && spaceDown) {
            spaceReleased();
            event.accepted = true;
        }
    }
    // (The window is left with Space down: its release goes elsewhere.)
    onActiveFocusChanged: {
        if (!activeFocus && spaceDown) {
            spaceDown = false;
            spaceHold.stop();
            if (deckNow.holding)
                deckNow.hold(false);
        }
    }
    Component.onCompleted: {
        // (Before the first list is asked for: what is left out of them.)
        applyOptions();
        takeOffline();
        titles = thing(watch.titlesJson);
        if (active)
            watch.open();
        progress = thing(watch.progressJson);
        const scene = dj.env("KQ_WATCH_SCENE");
        if (scene.length > 0)
            script.run(scene.split(","));
    }

    Settings {
        id: prefs
        location: StandardPaths.writableLocation(StandardPaths.GenericConfigLocation) + "/kinora-qml/window.ini"
        category: "watch"
        // 0..100, as the slider shows it.
        property real volume: 70
        property bool muted: false
        property bool autoplay: true
        // The height to play at most; 0 is Auto.
        property int quality: 0
        property bool captions: false
        property string captionLang: ""
        property bool theater: false
        // How much of a split the left half takes.
        property real splitRatio: 0.5
        // The "Continue from <device>" that was closed (device and video).
        property string continueHidden: ""
        // The speed each channel was last watched at: `{ channelId: speed }` as JSON.
        property string channelSpeeds: "{}"
    }

    // The second player of a split sees this where the first sees the view:
    // the video beside the main one, with nothing after it and no page.
    QtObject {
        id: sideView
        property var current: null
        property var play: ({})
        readonly property bool hasVideo: current !== null
        readonly property var chapters: play.chapters || []
        readonly property var saved: prefs
        readonly property var nextClip: null
        readonly property int queueAt: -1
        readonly property bool canGoBack: false
        readonly property bool theater: false
        readonly property real fade: view.fade
        readonly property string sleepWord: view.sleepWord
        readonly property string sleepKind: view.sleepKind
        readonly property var offline: view.offline
        function setSleep(kind) { view.setSleep(kind); }
        function offlineEntries(c) { return view.offlineEntries(c); }
        function titleEntries(c) { return view.titleEntries(c); }
        function titleOf(c) { return view.titleOf(c); }
        function copyLink(fromStart) { view.copyLink(fromStart, sidePane, sideView.current); }
        function say(text) { view.say(text); }
        function soundTaken() { view.soundTaken(); }
        function toggleFullscreen() { view.toggleFullscreen(); }
        function toggleTheater() {}
        function minimize() { view.minimize(); }
        function expand() {}
        function close() { view.closeTab(view.sideKey); }
        function next() {}
        function previous() {}
        function forceActiveFocus() { view.forceActiveFocus(); }
    }

    // (The way to the clipboard from QML: a text that is never shown.)
    TextEdit { id: clipboard; visible: false }
    Timer { id: spaceHold; interval: 320; onTriggered: if (view.spaceDown) view.deckNow.hold(true) }
    // The connection, looked at now and then while the mode shows.
    Timer { interval: 6000; repeat: true; running: view.active; triggeredOnStart: true; onTriggered: watch.checkNetwork() }
    // The sleep timer counts down; its last seconds fade the sound out.
    Timer {
        readonly property real fadeFor: 6
        interval: 250
        repeat: true
        running: view.sleepKind.length > 0 && view.hasVideo
        onTriggered: {
            let left;
            if (view.sleepKind === "end") {
                // (Only while it plays towards its end; a video that has no end has none.)
                left = stage.ready && !stage.live && stage.duration > 0 ? stage.duration - stage.position : 1e9;
                if (stage.ended)
                    left = 0;
            } else {
                left = (view.sleepAt - Date.now()) / 1000;
                view.sleepLeft = Math.max(0, left);
            }
            view.fade = Math.max(0, Math.min(1, left / fadeFor));
            if (left <= 0.15)
                view.fallAsleep();
        }
    }
    Timer { id: late; interval: 220; onTriggered: view.frozen(null) }
    // (What another device has moves on: looked at again now and then while Home shows.)
    Timer { interval: 20000; repeat: true; running: view.active && view.page === "browse" && view.connect !== null; onTriggered: view.clock = Date.now() }
    Connections {
        target: view.connect
        ignoreUnknownSignals: true
        function onWatchJsonChanged() { view.clock = Date.now(); }
    }

    Kinora.WatchController {
        id: watch
        onNotice: text => notice.say(text)
        onProgressJsonChanged: view.progress = view.thing(progressJson)
        onOfflineJsonChanged: view.takeOffline()
        onTitlesJsonChanged: view.titles = view.thing(titlesJson)
        onPlayStateChanged: {
            if (playState === "ready") {
                view.play = view.thing(playJson);
                // (A pasted link knew only its id.)
                if (view.current !== null && view.current.title.length === 0)
                    view.current = Object.assign({}, view.current, { title: view.play.title || "", channel: view.play.channel || "", channelId: view.play.channel_id || "",
                                                               seconds: view.play.seconds || 0 });
                stage.start();
            } else if (playState === "error") {
                stage.fail(playError);
            }
        }
        onDetailsJsonChanged: {
            view.details = view.thing(detailsJson);
            const known = view.details.clip;
            if (view.current !== null && known && view.current.thumb.length === 0 && known.thumb)
                view.current = Object.assign({}, view.current, { thumb: known.thumb });
        }
        onMedia: (what, value) => stage.steer(what, value)
        onSegments: (id, json) => {
            const found = view.rows(json);
            const known = Object.assign({}, view.sponsorMap);
            known[id] = found;
            view.sponsorMap = known;
            // (Nothing came: asked again the next time it is opened; a real answer is kept a day.)
            if (found.length === 0)
                delete view.sponsorAsked[id];
        }
        // The streams of the second half of a split.
        onLooked: (slot, id, json, error) => {
            if (slot !== "side" || sideView.current === null || sideView.current.vid !== id)
                return;
            if (error.length > 0) {
                sidePane.fail(error);
                return;
            }
            sideView.play = view.thing(json);
            if (sideView.current.title.length === 0)
                sideView.current = Object.assign({}, sideView.current, { title: sideView.play.title || "", channel: sideView.play.channel || "",
                                                                        channelId: sideView.play.channel_id || "", seconds: sideView.play.seconds || 0 });
            sidePane.start();
        }
    }

    // Typing waits a moment before asking, so a word is one question.
    Timer { id: wait; interval: 320; onTriggered: watch.search(view.query) }

    // ------------------------------------------------------------ the keys
    // YouTube's, as far as they go. Letters and digits only while nothing is typed.
    // In a split they act on the half that has the keys (`deckNow`).
    Shortcut { sequence: "K"; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.toggle() }
    // (Space plays or pauses when it comes up; held, it is 2× until then.)
    Shortcut { sequence: "Space"; autoRepeat: false; enabled: view.keysOn && view.hasVideo; onActivated: view.spacePressed() }
    Shortcut { sequence: "J"; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.jump(-10) }
    Shortcut { sequence: "L"; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.jump(10) }
    Shortcut { sequence: "Left"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.jump(-5) }
    Shortcut { sequence: "Right"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.jump(5) }
    Shortcut { sequence: "Up"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.volumeBy(5) }
    Shortcut { sequence: "Down"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.volumeBy(-5) }
    Shortcut { sequence: "M"; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.toggleMute() }
    Shortcut { sequence: "C"; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.toggleCaptions() }
    Shortcut { sequence: "F"; enabled: view.keysOn && view.watching; onActivated: view.toggleFullscreen() }
    Shortcut { sequence: "T"; enabled: view.keysOn && view.watching && !view.immersive && !view.splitShown; onActivated: view.toggleTheater() }
    Shortcut { sequence: "I"; enabled: view.keysOn && view.hasVideo; onActivated: view.page === "player" ? view.minimize() : view.expand() }
    Shortcut { sequences: [">", "Shift+."]; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.speedBy(1) }
    Shortcut { sequences: ["<", "Shift+,"]; enabled: view.keysOn && view.hasVideo; onActivated: view.deckNow.speedBy(-1) }
    Shortcut { sequence: "."; enabled: view.keysOn && view.watching; onActivated: view.deckNow.stepFrame(false) }
    Shortcut { sequence: ","; enabled: view.keysOn && view.watching; onActivated: view.deckNow.stepFrame(true) }
    Shortcut { sequences: ["N", "Shift+N"]; enabled: view.keysOn && view.hasVideo; onActivated: view.next() }
    Shortcut { sequences: ["P", "Shift+P"]; enabled: view.keysOn && view.hasVideo; onActivated: view.previous() }
    Shortcut { sequence: "Home"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.seekTo(0) }
    Shortcut { sequence: "End"; enabled: view.keysOn && view.watching; onActivated: view.deckNow.seekTo(Math.max(0, view.deckNow.duration - 1)) }
    Repeater {
        model: 10
        Item {
            id: digit
            required property int index
            Shortcut { sequence: String(digit.index); enabled: view.keysOn && view.watching; onActivated: view.deckNow.seekTo(view.deckNow.duration * digit.index / 10) }
        }
    }

    // Tabs, as a browser has them. (Ctrl+Tab and Ctrl+1/2 are the window's:
    // they switch Music and Watch, so tabs go by Ctrl+PgUp/PgDn and Alt+1..3.)
    Shortcut { sequence: "Ctrl+W"; enabled: view.active && !view.blocked && view.hasVideo; onActivated: view.closeTab(view.activeKey) }
    Shortcut { sequences: ["Ctrl+T", "Ctrl+Shift+T"]; enabled: view.active && !view.blocked; onActivated: view.reopenTab() }
    Shortcut { sequence: "Ctrl+PgDown"; enabled: view.active && !view.blocked && view.tabs.length > 1; onActivated: view.cycleTab(1) }
    Shortcut { sequence: "Ctrl+PgUp"; enabled: view.active && !view.blocked && view.tabs.length > 1; onActivated: view.cycleTab(-1) }
    Repeater {
        model: view.maxTabs
        Item {
            id: nth
            required property int index
            Shortcut {
                sequence: "Alt+" + (nth.index + 1)
                enabled: view.active && !view.blocked && nth.index < view.tabs.length
                onActivated: {
                    const key = view.tabs[nth.index].key;
                    if (key === view.mainKey) {
                        view.page = "player";
                        view.focusSide = "main";
                    } else {
                        view.switchTab(key);
                    }
                }
            }
        }
    }
    // The split: S makes or ends it, X swaps the sides, A keeps the sound
    // where it is, Tab gives the keys to the other half.
    Shortcut { sequence: "S"; enabled: view.keysOn && view.watching; onActivated: view.toggleSplit() }
    Shortcut { sequence: "X"; enabled: view.keysOn && view.splitShown; onActivated: view.swapSides() }
    Shortcut { sequence: "A"; enabled: view.keysOn && view.splitShown; onActivated: view.toggleAudioLock() }
    Shortcut { sequence: "Tab"; enabled: view.keysOn && view.splitShown; onActivated: view.otherSide() }

    // ------------------------------------------------------------ browsing
    SideRail {
        id: rail
        height: parent.height
        expanded: view.railWide
        visible: view.page === "browse"
        mode: "watch"
        items: [
            { key: "home", icon: "home", label: "Home", badge: 0 },
            { key: "subs", icon: "subscriptions", label: "Subscriptions", badge: 0 },
            { key: "history", icon: "history", label: "History", badge: 0 }
        ]
        current: view.paging || view.searching ? "" : (view.section === "offline" ? "home" : view.section)
        foot: watch.demo ? "Made-up videos" : (watch.signedIn ? "YouTube account" : "No YouTube account")
        footNote: watch.demo ? "Nothing is asked of YouTube" : (watch.signedIn ? "Feeds only. Playback is anonymous" : "Search works without one")
        onPicked: key => view.go(key)
        onFootPicked: view.settingsRequested()
        onModePicked: mode => view.modeRequested(mode)
    }

    Item {
        id: body
        x: view.railWidth
        width: view.stageWidth
        height: parent.height

        // ------------------------------------------------------------- the top
        Item {
            id: bar
            width: parent.width
            height: view.barHeight
            visible: !view.immersive
            z: 2

            LibraryButton {
                id: back
                visible: view.page === "player" || view.paging
                anchors { left: parent.left; leftMargin: view.gutter; verticalCenter: parent.verticalCenter }
                icon: "back"
                label: bar.width > 900 ? (view.page === "player" ? "Browse" : "Back") : ""
                hint: view.page === "player" ? "Keep watching in the corner (Esc)" : "Back"
                size: 38
                iconSize: 22
                onActivated: view.page === "player" ? view.minimize() : watch.closePage()
            }

            LibraryField {
                id: field
                readonly property real leftEdge: back.visible ? back.x + back.width + 12 : view.gutter
                readonly property real room: bar.width - leftEdge - view.gutter - barTools.width - 12
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(640, room)
                x: Math.max(leftEdge, Math.min(Math.round((bar.width - width) / 2), bar.width - view.gutter - barTools.width - 12 - width))
                placeholder: "Search videos and channels, or paste a link"
                busy: watch.searchState === "loading" && view.searching
                onEdited: text => {
                    view.query = text.trim();
                    if (view.query.length < 2 || watch.linkOf(text).length > 0) {
                        wait.stop();
                        watch.search("");
                    } else {
                        if (view.page === "player")
                            view.minimize();
                        if (view.paging)
                            watch.closePage();
                        wait.restart();
                    }
                }
                onAccepted: view.submit()
                onBlurred: view.forceActiveFocus()
            }

            Row {
                id: barTools
                anchors { right: parent.right; rightMargin: view.gutter; verticalCenter: parent.verticalCenter }
                spacing: 8

                LibraryButton {
                    visible: watch.signedIn && view.page === "browse"
                    icon: "refresh"
                    hint: "Refresh"
                    size: 38
                    enabled: !watch.refreshing
                    onActivated: watch.refresh()
                }
                LibraryButton {
                    icon: "settings"
                    hint: "Settings (Ctrl+,)"
                    size: 38
                    iconSize: 19
                    onActivated: view.settingsRequested()
                }
            }
        }

        // ------------------------------------------------------------ the pages
        Item {
            id: pages
            y: bar.height
            width: parent.width
            height: parent.height - bar.height
            clip: true
            visible: opacity > 0
            opacity: view.page === "browse" ? 1 : 0
            enabled: view.page === "browse"
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            WatchHome {
                readonly property bool shown: !view.searching && !view.paging
                anchors.fill: parent
                view: view
                watch: watch
                opacity: shown ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            WatchSearch {
                anchors.fill: parent
                view: view
                watch: watch
                opacity: view.searching ? 1 : 0
                visible: opacity > 0
                enabled: view.searching
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            WatchPage {
                anchors.fill: parent
                view: view
                watch: watch
                opacity: view.paging ? 1 : 0
                visible: opacity > 0
                enabled: view.paging
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }
        }

        // ----------------------------------------------------------- the player
        WatchPlayer {
            id: playerPage
            y: bar.height
            width: parent.width
            height: parent.height - bar.height
            view: view
            watch: watch
            visible: opacity > 0
            opacity: view.page === "player" ? 1 : 0
            enabled: view.page === "player"
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        }
    }

    // While browsing, the video is a card in the corner.
    Item {
        id: miniSlot
        readonly property real wide: Math.round(Math.max(280, Math.min(420, view.stageWidth * 0.3)))
        anchors { right: parent.right; bottom: parent.bottom; rightMargin: view.gutter; bottomMargin: view.gutter }
        width: wide
        height: Math.round(wide * 9 / 16) + 52
        visible: view.hasVideo && view.page === "browse"
    }

    // In fullscreen, the whole view.
    Item { id: fullSlot; anchors.fill: parent }

    // The video: one thing, moved between the page, the corner and the whole window.
    // In a split it has one half of where it is, and a second player the other.
    readonly property Item bigSlot: immersive ? fullSlot : playerPage.slot
    readonly property real splitGap: 6
    readonly property real leftWidth: Math.round((bigSlot.width - splitGap) * Math.max(0.25, Math.min(0.75, prefs.splitRatio)))
    readonly property real rightWidth: bigSlot.width - splitGap - leftWidth

    WatchStage {
        id: stage
        parent: view.immersive ? fullSlot : (view.page === "player" ? playerPage.slot : miniSlot)
        x: view.splitShown && view.flipped ? view.leftWidth + view.splitGap : 0
        width: view.splitShown ? (view.flipped ? view.rightWidth : view.leftWidth) : parent.width
        height: parent.height
        view: view
        watch: watch
        layout: view.immersive ? "full" : (view.page === "player" ? "page" : "mini")
        visible: view.hasVideo
        compact: view.splitShown
        silenced: view.splitShown && view.audioSide !== "main"
        focused: view.focusSide === "main"
        onEntered: view.touched("main", false)
        onPressed: view.touched("main", true)
    }

    WatchStage {
        id: sidePane
        parent: view.bigSlot
        x: view.flipped ? 0 : view.leftWidth + view.splitGap
        width: view.flipped ? view.leftWidth : view.rightWidth
        height: parent.height
        view: sideView
        host: view
        watch: watch
        side: true
        layout: view.immersive ? "full" : "page"
        visible: view.splitShown
        compact: true
        silenced: view.audioSide !== "side"
        focused: view.focusSide === "side"
        onEntered: view.touched("side", false)
        onPressed: view.touched("side", true)
    }

    // Between the halves: drag it to give one more room, two clicks for half and half.
    Rectangle {
        id: divider
        parent: view.bigSlot
        visible: view.splitShown
        x: view.leftWidth
        width: view.splitGap
        height: parent.height
        color: grip.pressed || grip.containsMouse ? Theme.alpha(Theme.accent, 0.9) : Theme.bg
        Behavior on color { ColorAnimation { duration: 100 } }

        Rectangle {
            anchors.centerIn: parent
            width: 2
            height: 36
            radius: 1
            color: Qt.rgba(1, 1, 1, grip.pressed || grip.containsMouse ? 0 : 0.35)
        }
        MouseArea {
            id: grip
            property real from: 0
            property real was: 0
            anchors { fill: parent; leftMargin: -5; rightMargin: -5 }
            hoverEnabled: true
            cursorShape: Qt.SplitHCursor
            preventStealing: true
            onPressed: mouse => {
                from = mapToItem(view, mouse.x, mouse.y).x;
                was = view.leftWidth;
            }
            onPositionChanged: mouse => {
                if (!pressed)
                    return;
                const moved = mapToItem(view, mouse.x, mouse.y).x - from;
                prefs.splitRatio = Math.max(0.25, Math.min(0.75, (was + moved) / Math.max(1, view.bigSlot.width - view.splitGap)));
            }
            onDoubleClicked: prefs.splitRatio = 0.5
        }
    }

    // A tab is dragged: where it can be dropped to split the view, and the tab under the pointer.
    Rectangle {
        visible: opacity > 0
        opacity: view.dragKey.length > 0 && view.page === "player" ? 1 : 0
        anchors { right: parent.right; top: parent.top; bottom: parent.bottom; topMargin: view.barHeight + 44; margins: 10 }
        width: Math.max(200, view.stageWidth * 0.3 - 10)
        radius: 16
        z: 4
        // (Dark under its tint: what it says is read over whatever is behind.)
        color: Qt.tint(Qt.rgba(0.06, 0.06, 0.07, 0.9), Theme.alpha(Theme.accent, view.dropReady ? 0.3 : 0.1))
        border.width: 2
        border.color: Theme.alpha(Theme.accent, view.dropReady ? 1 : 0.45)
        Behavior on opacity { NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }
        Behavior on color { ColorAnimation { duration: 110 } }

        Column {
            anchors.centerIn: parent
            spacing: 8
            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "split"; size: 30; color: Theme.accent }
            Text { anchors.horizontalCenter: parent.horizontalCenter; text: "Drop to watch side by side"; color: Theme.text; font.pixelSize: 14; font.weight: Font.Bold }
        }
    }
    Rectangle {
        readonly property var dragged: view.dragKey.length > 0 ? view.tabOf(view.dragKey) : null
        visible: dragged !== null
        x: view.dragAt.x + 12
        y: view.dragAt.y + 10
        z: 6
        width: Math.min(240, ghost.implicitWidth + 24)
        height: 34
        radius: 10
        color: Theme.surface3
        border.width: 1
        border.color: Theme.alpha(Theme.accent, 0.7)
        opacity: 0.95
        Text {
            id: ghost
            anchors { left: parent.left; right: parent.right; margins: 12; verticalCenter: parent.verticalCenter }
            elide: Text.ElideRight
            text: parent.dragged ? parent.dragged.clip.title : ""
            color: Theme.text
            font.pixelSize: 13
            font.weight: Font.DemiBold
        }
    }

    // A video's or a tab's menu, at the pointer.
    Item { id: pointer; width: 1; height: 1 }
    ActionMenu { id: menu; z: 7; readonly property real cardWidth: 230 }

    LibraryNotice {
        id: notice
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 20 }
        z: 5
    }

    // KQ_WATCH_SCENE: steps for looking at the screens without a hand on them
    // (dev/watch.sh), a comma apart: `wait:SECONDS`, `play:ID`, `seek:SECONDS`,
    // `pause`, `theater`, `full`, `mini`, `expand`, `menu:PANE`, `controls`,
    // `captions`, `end`, `search:WORDS`, `channel:ID`, `list:ID`, `section:KEY`, `chip:N` (a topic of Home),
    // `queue:ID` (a playlist, played from its first video), `speed:STEPS`, `next`,
    // `more` (the whole description); tabs: `tab:ID` (opens in a new tab),
    // `switch:N`, `closetab`, `reopen`; the split: `split` (with the next tab, or
    // `split:N`), `swap`, `ratio:0.6`, `side:main|side` (the keys and the sound),
    // `lock`, `unsplit`, `key:toggle|jump:N|seek:N` (on the half with the keys);
    // `undo` (the last sponsor skip), `skip` (the offered one), `continue` (from the other device),
    // `menu-card` (the menu of a video's card), `drag:N` (a tab held over the split's edge);
    // offline: `save:ID`, `unsave:ID`, `retry:ID`, `section:offline`; `hold` / `hold:off` (2×),
    // `space:MS` (Space held that long), `sleep:end|15|off`, `frame` (saves the picture), `copy` / `copy:start`.
    Timer {
        id: script
        property var steps: []
        // (As the feed has it, when it does: a tab then has its title and picture at once.)
        function clip(id) {
            return view.norm(view.rows(watch.feedJson).find(c => c.id === id) || { id: id });
        }
        function run(list) {
            steps = list;
            interval = 900;
            start();
        }
        onTriggered: {
            if (steps.length === 0)
                return;
            const step = steps.shift();
            const at = step.indexOf(":");
            const what = at < 0 ? step : step.slice(0, at), arg = at < 0 ? "" : step.slice(at + 1);
            interval = 350;
            if (what === "wait")
                interval = Math.round(Number(arg) * 1000);
            else if (what === "play")
                view.open(script.clip(arg));
            else if (what === "warm")
                watch.warm(arg);
            else if (what === "chip")
                watch.selectChip(Number(arg));
            else if (what === "seek")
                stage.seekTo(Number(arg));
            else if (what === "pause")
                stage.setPlaying(false);
            else if (what === "theater")
                view.toggleTheater();
            else if (what === "full")
                view.fakeFull = !view.fakeFull;
            else if (what === "mini")
                view.minimize();
            else if (what === "expand")
                view.expand();
            else if (what === "menu")
                stage.openMenu(arg);
            else if (what === "settings")
                view.settingsRequested();
            else if (what === "morelangs")
                stage.moreLanguages(arg);
            else if (what === "controls") {
                stage.pin = true;
                sidePane.pin = true;
            }
            else if (what === "captions")
                stage.toggleCaptions();
            else if (what === "end")
                stage.seekTo(Math.max(0, stage.duration - 1.5));
            else if (what === "search") {
                field.text = arg;
                view.query = arg;
                watch.search(arg);
            } else if (what === "channel")
                view.openChannel(arg);
            else if (what === "list")
                view.openList(arg);
            else if (what === "queue") {
                pendingQueue.listId = arg;
                view.openList(arg);
            } else if (what === "section")
                view.go(arg);
            else if (what === "speed")
                stage.speedBy(Number(arg));
            else if (what === "next")
                view.next();
            else if (what === "more")
                playerPage.showMore();
            else if (what === "tab")
                view.openInTab(script.clip(arg));
            else if (what === "switch")
                view.switchTab(view.tabs[Number(arg)].key);
            else if (what === "closetab")
                view.closeTab(view.activeKey);
            else if (what === "reopen")
                view.reopenTab();
            else if (what === "split") {
                if (arg.length > 0)
                    view.splitWith(view.tabs[Number(arg)].key);
                else
                    view.toggleSplit();
            } else if (what === "unsplit")
                view.endSplit();
            else if (what === "swap")
                view.swapSides();
            else if (what === "ratio")
                prefs.splitRatio = Number(arg);
            else if (what === "side")
                view.hear(arg, false);
            else if (what === "lock")
                view.toggleAudioLock();
            else if (what === "key") {
                const parts = arg.split("=");
                if (parts[0] === "toggle")
                    view.deckNow.toggle();
                else if (parts[0] === "jump")
                    view.deckNow.jump(Number(parts[1]));
                else if (parts[0] === "seek")
                    view.deckNow.seekTo(Number(parts[1]));
            } else if (what === "undo")
                stage.undoSkip(stage.skipFrom);
            else if (what === "skip") {
                if (stage.offered !== null)
                    stage.skipOver(stage.offered, false);
            } else if (what === "continue") {
                if (view.watchOffer !== null)
                    view.continueFrom(view.watchOffer.key);
            } else if (what === "menu-card")
                view.menuFor(view, view.width * 0.55, view.height * 0.4, view.norm({ id: arg, title: "A video" }));
            else if (what === "save")
                view.saveOffline(script.clip(arg));
            else if (what === "unsave")
                watch.removeOffline(arg);
            else if (what === "retry")
                watch.retryOffline(arg);
            else if (what === "hold")
                view.deckNow.hold(arg !== "off");
            else if (what === "sleep")
                view.setSleep(arg === "off" ? "" : arg);
            else if (what === "frame")
                stage.saveFrame();
            else if (what === "copy")
                view.copyLink(arg === "start");
            else if (what === "space") {
                // (As the key does it: down, held for so many ms, up.)
                view.spacePressed();
                spaceUp.interval = Number(arg) || 60;
                spaceUp.restart();
            }
            else if (what === "drag") {
                view.dragKey = arg.length > 0 ? view.tabs[Number(arg)].key : "";
                view.dragAt = Qt.point(view.width - 160, view.height * 0.5);
            }
            if (steps.length > 0)
                start();
        }
    }
    Timer { id: spaceUp; onTriggered: view.spaceReleased() }
    QtObject { id: pendingQueue; property string listId }
    Connections {
        target: watch
        function onPageStateChanged() {
            if (watch.pageState !== "ready" || pendingQueue.listId.length === 0)
                return;
            const page = view.thing(watch.pageJson);
            if (page.kind === "list" && page.list && page.list.id === pendingQueue.listId) {
                pendingQueue.listId = "";
                view.openQueue((page.clips || []).map(view.norm), 0, page.list.title);
            }
        }
    }
}
