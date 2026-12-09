#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# Generates golden test media (no real footage) into tests/golden/media on
# macOS, as make-media.ps1 does on Windows:
#   talking.mp4  - a "talking head": test pattern + text-to-speech with long pauses
#                  and a restarted sentence (a retake)
#   broll.mp4    - 4 s of moving pattern with background tone and no speech
# Needs macOS (`say`) and FFmpeg on PATH. The voice differs from Windows', so
# run.ps1 checks lengths against the media, not fixed numbers.
set -euo pipefail

out="$(cd "$(dirname "$0")" && pwd)/media"
mkdir -p "$out"
speech="$out/speech.aiff"

# [[slnc N]] is N milliseconds of silence, like SSML's <break> on Windows.
say -r 175 -o "$speech" "Welcome to the DenkoCut demo. [[slnc 1800]] \
Today we are going to [[slnc 500]] \
Today we are going to learn how to edit a video just by describing what you want. [[slnc 2200]] \
It removes long pauses and repeated takes automatically. [[slnc 1500]] \
Thanks for watching, and see you next time. [[slnc 800]]"

ffmpeg -y -hide_banner -loglevel error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30" -i "$speech" \
  -shortest -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -b:a 128k "$out/talking.mp4"

ffmpeg -y -hide_banner -loglevel error \
  -f lavfi -i "mandelbrot=size=1280x720:rate=30" -f lavfi -i "sine=frequency=220:sample_rate=48000" \
  -t 4 -c:v libx264 -preset veryfast -pix_fmt yuv420p -c:a aac -b:a 96k -af "volume=0.05" "$out/broll.mp4"

rm "$speech"
echo "Generated: $out/talking.mp4, $out/broll.mp4"
