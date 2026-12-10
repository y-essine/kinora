# Kinora social: profiles, follows, messages, listening activity

The contract between kinora-server (`spikes/backend`) and the iOS app (`spikes/ios/app`). Both sides build
against this file; a change to it is made here first. All routes need `Authorization: Bearer <access>`
unless marked public. Names are the account names (unique, 2-24 chars, case-insensitive match).

## Privacy model (Instagram-like)

- Profiles are **private by default**. Anyone can find a private profile (search, suggestions) and see its
  card (name, display name, avatar seed, bio, follower/following counts), but not its content: likes,
  playlists, listening, followers/following lists.
- Following a private profile sends a **follow request**; the owner accepts or declines. A public profile
  is followed at once. Turning a profile public accepts every pending request.
- "Visible" = the profile is public, or I follow it (accepted), or it is me.
- **Listening activity** (what someone plays now) is shared only if they have `share_listening` on (default
  on) and their profile is visible to me.
- **Blocks**: a block removes follows both ways, hides each from the other everywhere (search, suggestions,
  profiles 404, messages refused). Reports are stored for review.
- **Messages**: anyone may message anyone they can see in search, but if the recipient does not follow the
  sender, the conversation lands in the recipient's **message requests** (no unread badge, the sender
  can't see it was read) until accepted. Declining deletes it for the recipient and stops further
  messages from that sender until they follow each other.

## Types

    UserCard  = { id, name, display: string|null, bio: string|null, seed: string, public: bool,
                  followers: int, following: int,
                  rel: { following: "none"|"requested"|"yes", follows_me: bool } }
    Track     = { id, title, artist, cover: string|null, duration: number|null }      // the app's TrackView
    Profile   = UserCard & { visible: bool, now: Now|null, likes: Track[]|null (latest 30),
                  playlists: { id, name, count, cover: string|null }[]|null }        // null when not visible
    Now       = { track: Track, playing: bool, at: ms since epoch }
    Message   = { id, conversation, author: id, at: ms, text: string|null, track: Track|null,
                  kind: "text"|"track" }
    Conversation = { id, with: UserCard, last: Message|null, unread: int, request: bool,
                  seen: message id|null }

`seed` is what the app's Avatar draws from (the user id is fine). Times are ms since epoch.
User and conversation ids are UUID strings; a message id is an integer that only grows (a newer message
has a bigger id), which is what `before` and `upto` compare. `Conversation.seen` is the newest message
the other side has read (null: none, or they haven't accepted my request). A request has `unread: 0`.
Errors are `{ error, message }` with 400 (bad input), 403, 404, 429.

## Profiles

- `GET /v1/me/profile` → `UserCard & { share_listening: bool }`
- `PATCH /v1/me/profile` `{ display? (≤ 40 chars), bio? (≤ 150 chars), public?, share_listening? }` → same
  (`null` or `""` clears display or bio; longer than the limit → 400)
- `GET /v1/users/{name}` → `Profile` (404 if blocked either way or unknown)
- `GET /v1/users/search?q=` → `UserCard[]` (prefix/substring on name and display, ≤ 20, excludes me and blocks)
- `GET /v1/users/suggested` → `(UserCard & { reason: string })[]` (≤ 20), e.g. reasons
  "Followed by bokbok", "Also likes Tchami", "New on Kinora". Ranking: friends of friends, then shared
  liked artists (from the synced library), then recent public profiles. Excludes me, people I follow or
  have requested, and blocks. Several friends in common read "Followed by bokbok and 2 more". "Also
  likes …" is only ever said of a public profile (a private profile's likes are its content).
- `GET /v1/users/{name}/followers`, `/following` → `UserCard[]` (403 when not visible; newest first, ≤ 200)
- `GET /v1/users/{name}/playlists/{id}` → `{ id, name, tracks: Track[] }` (403 when not visible): the
  tracks of one of the profile's `playlists`

## Follows

- `POST /v1/users/{name}/follow` → `{ following: "yes"|"requested" }` (404 if blocked either way or unknown)
- `DELETE /v1/users/{name}/follow` → 204 (unfollow, or cancel my request)
- `GET /v1/me/requests` → `UserCard[]` (incoming follow requests, newest first)
- `POST /v1/me/requests/{name}/accept` → 204; `DELETE /v1/me/requests/{name}` → 204 (decline)
- `DELETE /v1/me/followers/{name}` → 204 (remove a follower)
- `POST /v1/users/{name}/block`, `DELETE /v1/users/{name}/block` → 204; `GET /v1/me/blocks` → `UserCard[]`
- `POST /v1/users/{name}/report` `{ reason: string ≤ 500 }` → 204

## Listening activity

- `POST /v1/me/now` `{ track: Track|null, playing: bool }` → 204. The app sends it on track change and
  play/pause (not on every position report); `track: null` clears it. The last value is kept in the
  db; considered stale after 15 min without an update while playing (it is then returned with
  `playing: false`, so a track longer than that needs a repeat of the call).
- `GET /v1/me/friends/now` → `(Now & { user: UserCard })[]`: people I follow whose activity I may see,
  playing in the last 15 min first, then the last thing they played (≤ 50).

## Messages

- `GET /v1/conversations?requests=0|1` → `Conversation[]` (newest activity first; a conversation with no
  message to show, e.g. just opened or deleted for me, is not listed)
- `POST /v1/conversations` `{ to: name }` → `Conversation` (the existing one if any; 404 if blocked either
  way or unknown)
- `GET /v1/conversations/{id}/messages?before=<message id>&limit=50` → `Message[]` (newest last, limit ≤ 100)
- `POST /v1/conversations/{id}/messages` `{ text?: string ≤ 2000, track?: Track }` (at least one) → `Message`
  (`kind` is "track" whenever there is a track). 403 when refused: a block either way, or my request was
  declined and we don't follow each other.
- `POST /v1/conversations/{id}/read` `{ upto: message id }` → 204 (does nothing on a request I haven't
  accepted)
- `POST /v1/conversations/{id}/accept` → 204 (a message request); `DELETE /v1/conversations/{id}` → 204
  (delete for me / decline a request)
- `GET /v1/me/unread` → `{ messages: int, requests: int, follow_requests: int }` (for tab badges:
  unread messages in the inbox, message requests waiting, follow requests waiting)

A conversation is 404 for anyone but its two members. A message request also stops being one when its
recipient answers in it or follows the sender.

Rate limits: 30 messages/min per sender, 60 follow actions/hour (follow, unfollow, block, report), 60 new
conversations/hour; over that → 429.

## Realtime

`GET /v1/me/socket` (WebSocket). First client message `{ "t": "hello", "token": "<access>" }` (within
10 s; `?token=<access>` on the URL works too). The server answers `{ "t": "ready", "user": id }` and an
`unread`, or `{ "t": "error", "message": "unauthorized" }` and closes. Then it pushes:

    { "t": "message", "message": Message, "conversation": Conversation }
    { "t": "read", "conversation": id, "upto": message id, "by": user id }
    { "t": "follow", "user": UserCard, "requested": bool }    // someone followed / requested me
    { "t": "accepted", "user": UserCard }                       // my request was accepted
    { "t": "now", "user": UserCard, "now": Now|null }           // a friend's activity changed
    { "t": "unread", "messages": int, "requests": int, "follow_requests": int }

`message` also goes to the sender's own devices (the conversation as the sender sees it), so a second
device stays in step: drop a message whose id is already shown. `read` is sent to the other side only,
and never for a request. `now` goes to accepted followers, and is `null` when the user clears it or
turns `share_listening` off. Ignore unknown `t`.

Client pings `{ "t": "ping" }` every 25 s (Cloudflare closes idle sockets at 100 s); server answers
`{ "t": "pong" }`. Reconnect with backoff; after reconnecting, the app refetches unread and the open
conversation.

No push notifications (the app is signed with a free Apple ID: no APNs). While Kinora is open or playing
in the background, the socket is live; the app may show an in-app toast for new messages.
