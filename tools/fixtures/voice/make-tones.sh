#!/bin/sh
# Writes the Ogg/Opus voice-note samples for the 10k test chat (spec P0-08, R7):
# 48 kHz mono sine tones of about 1 s, 5 s, 30 s and 150 s, in the format WAHA
# expects for voice notes (research sending-messages.md §6), at 16 kbps
# constrained VBR (typical for voice notes; a pure tone at plain VBR runs
# much higher and would eat the 1 MB fixture budget). Needs ffmpeg with
# libopus. Run from anywhere; the files land next to this script.
set -eu
cd "$(dirname "$0")"
command -v ffmpeg >/dev/null 2>&1 || { echo "make-tones.sh: ffmpeg is required (brew install ffmpeg, apt install ffmpeg, winget install ffmpeg)" >&2; exit 1; }
tone() { # seconds frequency
    ffmpeg -hide_banner -loglevel error -y \
        -f lavfi -i "sine=frequency=$2:duration=$1" \
        -c:a libopus -b:a 16k -vbr constrained -ar 48000 -ac 1 \
        -map_metadata -1 -fflags +bitexact -flags:a +bitexact \
        "tone-$1s.ogg"
}
tone 1 440
tone 5 523
tone 30 659
tone 150 392
ls -l tone-*.ogg
