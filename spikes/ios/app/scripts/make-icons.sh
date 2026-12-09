#!/usr/bin/env bash
# The "Two decks" mark (two overlapping circles; the lens is the mix) as SVGs and 1024 px app icons.
# Palettes: mono (dark-mode default), paper (light mode), tinted (iOS tints it), acid, signal (alternate icons).
set -euo pipefail
cd "$(dirname "$0")/../assets/brand"

# name bg deckA deckB lens
palettes=(
  "mono   #0B0B0D #3A3A40 #8A8A92 #FFFFFF"
  "paper  #F4F2EE #0B0B0D #9A978F #F4F2EE"
  "tinted #000000 #5A5A5A #A0A0A0 #FFFFFF"
  "acid   #0B0B0D #C8FF2E #3D3D44 #0B0B0D"
  "signal #0B0B0D #FF2D3B #F4F2EE #0B0B0D"
)

mark() { # deckA deckB lens -> the mark's shapes on a 200 grid, centred
  printf '<circle cx="78" cy="100" r="46" fill="%s"/><circle cx="122" cy="100" r="46" fill="%s"/><path d="M100 59.6A46 46 0 0 1 100 140.4A46 46 0 0 1 100 59.6Z" fill="%s"/>' "$1" "$2" "$3"
}

for p in "${palettes[@]}"; do
  read -r name bg a b lens <<<"$p"
  # App icon: full bleed square (iOS rounds the corners itself).
  printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200"><rect width="200" height="200" fill="%s"/>%s</svg>\n' \
    "$bg" "$(mark "$a" "$b" "$lens")" > "icon-$name.svg"
  rsvg-convert -w 1024 -h 1024 "icon-$name.svg" -o "icon-$name.png"
  # The bare mark (no background), for the splash, the header and the README.
  printf '<svg xmlns="http://www.w3.org/2000/svg" viewBox="24 46 152 108">%s</svg>\n' "$(mark "$a" "$b" "$lens")" > "mark-$name.svg"
done
# iOS app icons must be opaque (no alpha channel).
for f in icon-*.png; do magick "$f" -background black -alpha remove -alpha off "$f"; done
# Splash: the mono mark, centred on the app's background.
rsvg-convert -w 512 mark-mono.svg -o splash-mark.png
echo "icons in $(pwd)"
