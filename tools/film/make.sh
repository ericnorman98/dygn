#!/usr/bin/env bash
# Makes the film on the website from the real program: site/dygn.mp4, its captions and its first picture.
# Needs ffmpeg, Chromium and the font Noto Sans.
set -euo pipefail
cd "$(dirname "$0")/../.."

START_S=3
END_S=4
FADE_S=0.5
FRAMES_PER_S=30

work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT

cargo build --locked --release -p dygn-app --example film
target/release/examples/film "$work/window.mkv" "$work/captions.srt" &
filming=$!
for card in start end; do
    chromium --headless --no-sandbox --disable-gpu --hide-scrollbars --window-size=1920,1080 \
        --user-data-dir="$work/profile" --screenshot="$work/$card.png" "file://$PWD/tools/film/card.html#$card" 2>/dev/null
done
wait "$filming"

length="$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$work/window.mkv")"
style="FontName=Noto Sans,FontSize=11,PrimaryColour=&H00DFECF1,OutlineColour=&H0038231B,BorderStyle=1,Outline=0,Shadow=0,Alignment=2,MarginV=7"
end_fade="$(awk "BEGIN { print $START_S - $FADE_S + $length - $FADE_S }")"
# The captions get a band of their own under the window, so that they never cover it.
ffmpeg -v error -y \
    -loop 1 -framerate $FRAMES_PER_S -t $START_S -i "$work/start.png" \
    -i "$work/window.mkv" \
    -loop 1 -framerate $FRAMES_PER_S -t $END_S -i "$work/end.png" \
    -filter_complex "
        [0]format=yuv420p,settb=AVTB[start];
        [1]pad=1920:1080:0:0:0x1B2338,subtitles='$work/captions.srt':force_style='$style',format=yuv420p,settb=AVTB[window];
        [2]format=yuv420p,settb=AVTB[end];
        [start][window]xfade=duration=$FADE_S:offset=$(awk "BEGIN { print $START_S - $FADE_S }")[first];
        [first][end]xfade=duration=$FADE_S:offset=$end_fade[film]" \
    -map "[film]" -c:v libx264 -preset slow -crf 21 -pix_fmt yuv420p -movflags +faststart -an site/dygn.mp4

ffmpeg -v error -y -ss 25.5 -i site/dygn.mp4 -frames:v 1 -vf "crop=1920:984:0:0,scale=1600:-2" -q:v 3 site/film.jpg
ls -l site
