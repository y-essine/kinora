#!/bin/sh
# Writes Watch mode's made-up YouTube to target/dev/watch and prints that path:
# three short videos (test patterns, picture and sound apart as YouTube hands
# them out, at 720p and 360p), captions, sponsor segments, pictures for the cards and a feed.json
# that lists them as two dozen videos, channels and playlists. Run the app on
# it with KQ_WATCH_DEMO=<that path>: nothing is asked of YouTube (dev/watch.sh).
cd "$(dirname "$0")/.." || exit 1
out="$PWD/target/dev/watch"
mkdir -p "$out"

video() { # name seconds source tone
    for height in 720 360; do
        [ -s "$out/$1-$height.mp4" ] && continue
        ffmpeg -v error -y -f lavfi -i "$3" -t "$2" -vf "scale=-2:$height,format=yuv420p" -r 24 -g 48 \
            -c:v libx264 -preset ultrafast -crf 30 -an "$out/$1-$height.mp4" || exit 1
    done
    [ -s "$out/$1.m4a" ] || ffmpeg -v error -y -f lavfi -i "sine=f=$4:r=48000:d=$2" -af "volume=0.25" -ac 2 -c:a aac -b:a 96k "$out/$1.m4a" || exit 1
}

video a 150 "testsrc2=s=1280x720:r=24" 220
video b 240 "gradients=s=1280x720:r=24:speed=0.03:seed=7" 277
video c 60 "life=s=320x180:r=24:mold=10:ratio=0.1:death_color=#12141c:life_color=#ffb454,scale=1280:720:flags=neighbor" 330

captions() { # file language-word
    [ -s "$out/$1" ] && return
    {
        echo "WEBVTT"
        echo
        i=0
        while [ $i -lt 30 ]; do
            printf '00:%02d:%02d.000 --> 00:%02d:%02d.500\n%s %d\n\n' $((i * 5 / 60)) $((i * 5 % 60)) $(((i * 5 + 4) / 60)) $(((i * 5 + 4) % 60)) "$2" $((i + 1))
            i=$((i + 1))
        done
    } > "$out/$1"
}
captions a.en.vtt "Caption line"
captions a.fr.vtt "Ligne de sous-titre"

i=0
while [ $i -lt 24 ]; do
    [ -s "$out/thumb-$i.jpg" ] || ffmpeg -v error -y -f lavfi -i "gradients=s=640x360:seed=$((i * 37 + 5)):nb_colors=$((3 + i % 4)):speed=0.00001" -frames:v 1 -q:v 4 "$out/thumb-$i.jpg" || exit 1
    i=$((i + 1))
done
i=0
while [ $i -lt 6 ]; do
    [ -s "$out/avatar-$i.jpg" ] || ffmpeg -v error -y -f lavfi -i "gradients=s=176x176:seed=$((i * 91 + 3)):nb_colors=2:speed=0.00001" -frames:v 1 -q:v 4 "$out/avatar-$i.jpg" || exit 1
    i=$((i + 1))
done
[ -s "$out/banner.jpg" ] || ffmpeg -v error -y -f lavfi -i "gradients=s=1600x264:seed=11:nb_colors=4:speed=0.00001" -frames:v 1 -q:v 4 "$out/banner.jpg" || exit 1

python3 -I - "$out" <<'EOF' || exit 1
import json, sys

out = sys.argv[1]
channels = [
    ("UCdemo-kettle", "Kettle & Leaf", "@kettleandleaf", 482000, "Tea, slowly. New videos on Sundays."),
    ("UCdemo-bench", "The Workbench", "@theworkbench", 1930000, "Small machines, taken apart and put back."),
    ("UCdemo-trails", "Long Trails", "@longtrails", 96400, "Walking far, filming little."),
    ("UCdemo-pixels", "Pixel Kitchen", "@pixelkitchen", 12800, "Shaders, test cards and other comfort food."),
    ("UCdemo-night", "Night Bus Radio", "@nightbusradio", 730000, "Sets recorded after midnight."),
    ("UCdemo-orbit", "Low Orbit", "@loworbit", 3410000, "Space, explained with string."),
]
titles = [
    "How a mechanical watch keeps time", "Brewing oolong in a gaiwan, start to finish", "Seven days alone on the ridge trail",
    "Writing a ray marcher in 100 lines", "Night Bus Radio 041: rain on the windows", "Why the Moon is slowly leaving us",
    "Restoring a 1974 film projector", "The quiet art of sharpening a knife", "I rebuilt my desk for the fourth time",
    "What test cards were actually for", "Deep house for long drives (2 hour set)", "The first photograph of a black hole, explained",
    "A bicycle that folds into a backpack", "Matcha: whisking without the foam fails", "Crossing the plateau before the snow",
    "Gradients are harder than they look", "Night Bus Radio 040: last tram home", "How we know the age of the universe",
    "Fixing a typewriter with a paperclip", "Cold brew, measured properly", "Sleeping in a hammock at 2000 m",
    "Conway's Game of Life on a GPU", "Slow jams for a slow Sunday", "Landing on a comet: ten years later",
]
media = [("a", 150), ("b", 240), ("c", 60)]
ages = ["3 hours ago", "1 day ago", "2 days ago", "5 days ago", "1 week ago", "3 weeks ago", "1 month ago", "4 months ago", "1 year ago", "3 years ago"]
chapters = "0:00 Intro\n0:20 What it is\n0:45 Taking it apart\n1:20 Putting it back (mostly)\n2:05 Does it work?"
# As a much-translated video has them: its own language by hand and by machine, and a long list of others.
many = [{"url": "a.en.vtt", "lang": "en", "name": "English"}, {"url": "a.en.vtt", "lang": "en", "name": "English (auto-generated)", "auto": True}]
many += [{"url": "a.fr.vtt" if code == "fr" else "a.en.vtt", "lang": code, "name": word, "auto": code in ("id", "vi")} for code, word in [
    ("ar", "Arabic"), ("zh-Hans", "Chinese (Simplified)"), ("nl", "Dutch"), ("fr", "French"), ("de", "German"), ("hi", "Hindi"),
    ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"), ("ko", "Korean"), ("pl", "Polish"), ("pt-BR", "Portuguese (Brazil)"),
    ("ru", "Russian"), ("es", "Spanish"), ("tr", "Turkish"), ("vi", "Vietnamese")]]
clips = []
for i, title in enumerate(titles):
    name, seconds = media[i % 3]
    channel = channels[i % 6]
    description = f"{title}.\n\n"
    if name == "a":
        description += chapters + "\n\n"
    description += ("Filmed over a long weekend. Notes and sources: https://example.org/notes\n"
                    "Thanks to everyone who wrote in after the last one.\n\nMusic: a 220 Hz sine, generously looped.")
    clips.append({
        "id": f"demo-{i:02d}-{name}", "title": title, "channel": channel[1], "channel_id": channel[0], "thumb": f"thumb-{i}.jpg",
        "seconds": seconds, "views": [1840, 48200, 913000, 2400000, 15600000, 720][i % 6] * (1 + i % 4), "age": ages[i % len(ages)], "live": False,
        "description": description, "likes": 1200 * (i + 1),
        "renditions": {"720": f"{name}-720.mp4", "360": f"{name}-360.mp4"}, "audio": f"{name}.m4a",
        "captions": many if name == "a" else [],
        # What SponsorBlock would say (nothing is asked of it): skipped parts, and ones only offered.
        "segments": {"a": [{"start": 0, "end": 8, "category": "intro"}, {"start": 30, "end": 48, "category": "sponsor"},
                           {"start": 100, "end": 108, "category": "interaction"}],
                     "b": [{"start": 60, "end": 80, "category": "selfpromo"}, {"start": 222, "end": 240, "category": "outro"}],
                     "c": []}[name],
    })
# One that YouTube refuses, one whose file is gone.
clips.append({"id": "blocked-demo", "title": "A video YouTube only plays signed in", "channel": channels[1][1], "channel_id": channels[1][0],
              "thumb": "thumb-3.jpg", "seconds": 95, "views": 120000, "age": "2 years ago", "live": False})
clips.append({"id": "broken-demo", "title": "A video whose stream is gone", "channel": channels[3][1], "channel_id": channels[3][0],
              "thumb": "thumb-9.jpg", "seconds": 40, "views": 310, "age": "6 years ago", "live": False,
              "renditions": {"720": "gone-720.mp4"}, "audio": ""})
# Two Shorts among the subscriptions (left out unless Settings says otherwise), and one that makes YouTube push back.
for n, title in enumerate(["When the kettle whistles #shorts", "A knife through paper, in slow motion #shorts"]):
    clips.append({"id": f"short-{n}-c", "title": title, "channel": channels[n][1], "channel_id": channels[n][0], "thumb": f"thumb-{20 + n}.jpg",
                  "seconds": 42, "views": 880000 * (n + 1), "age": "6 hours ago", "live": False, "short": True, "description": title,
                  "renditions": {"720": "c-720.mp4", "360": "c-360.mp4"}, "audio": "c.m4a", "captions": [], "segments": []})
clips.append({"id": "botcheck-demo", "title": "A video YouTube answers with a robot check", "channel": channels[5][1], "channel_id": channels[5][0],
              "thumb": "thumb-14.jpg", "seconds": 300, "views": 5100, "age": "1 month ago", "live": False,
              "renditions": {"720": "b-720.mp4"}, "audio": "b.m4a"})
feed = {
    "clips": clips,
    "channels": [{"id": c[0], "name": c[1], "handle": c[2], "subscribers": c[3], "avatar": f"avatar-{i}.jpg", "banner": "banner.jpg", "about": c[4]}
                 for i, c in enumerate(channels)],
    "lists": [
        {"id": "PLdemo-fixing", "title": "Fixing things", "thumb": "thumb-6.jpg", "owner": "The Workbench", "count": 5,
         "clips": [clips[i]["id"] for i in (6, 0, 18, 12, 8)]},
        {"id": "PLdemo-space", "title": "Space, in order", "thumb": "thumb-5.jpg", "owner": "Low Orbit", "count": 4,
         "clips": [clips[i]["id"] for i in (5, 11, 17, 23)]},
    ],
    "subscriptions": ["short-0-c"] + [clips[i]["id"] for i in (1, 4, 6, 9)] + ["short-1-c"] + [clips[i]["id"] for i in (13, 16, 19, 22, 2, 10)],
    "later": [clips[i]["id"] for i in (11, 3, 20, 7)],
}
with open(out + "/feed.json", "w") as f:
    json.dump(feed, f, indent=1)
EOF
echo "$out"
