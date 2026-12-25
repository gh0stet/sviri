#!/usr/bin/env bash
# Fails unless a libmpv DLL was built without GPL or nonfree parts.
#
# mpv and FFmpeg both embed their build options and licence in the binary, so this checks
# the file that ships, not the script that was meant to produce it.
set -euo pipefail

dll=${1:?usage: check-license.sh <libmpv-2.dll>}
text=$(strings -n 6 "$dll")
bad=0

need() { grep -qE -- "$1" <<<"$text" || { echo "missing: $2"; bad=1; }; }
deny() { if grep -E -- "$1" <<<"$text"; then echo "found: $2"; bad=1; fi; }

need '-Dgpl=false' 'mpv built with -Dgpl=false'
for lib in avcodec avfilter avformat avutil swresample swscale; do
    need "^(lib$lib license: )?LGPL version 2\.1 or later" "$lib under LGPL 2.1 or later"
done
deny '--enable-(gpl|nonfree|version3)' 'an FFmpeg option that changes the licence'
deny '^(lib[a-z]+ license: )?(GPL version|nonfree and unredistributable)' 'a GPL or nonfree FFmpeg library'

[ "$bad" = 0 ] && echo "$(basename "$dll"): LGPL 2.1 or later, no GPL or nonfree parts"
exit "$bad"
