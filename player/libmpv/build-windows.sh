#!/usr/bin/env bash
# Cross-compiles an audio-only, LGPL libmpv-2.dll for 64-bit Windows from pinned sources.
#
# Usage (Debian or Ubuntu):
#   apt-get install git meson ninja-build nasm pkg-config python3-jinja2 mingw-w64
#   player/libmpv/build-windows.sh <work-dir>
#
# Output: <work-dir>/dist, holding the DLL, the licence texts and the list of sources.
# Rerunning reuses finished steps. Delete <work-dir> after changing a pin or an option.
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
work=$(mkdir -p "${1:?usage: build-windows.sh <work-dir>}" && cd "$1" && pwd)
src=$work/src prefix=$work/prefix dist=$work/dist
host=x86_64-w64-mingw32
jobs=$(nproc)

# FFmpeg stays on 8.1: with 9.0, mpv 0.42 drops the first 23 ms of every AAC file in MP4. The tests in
# player/tests/playback.rs catch that, so run them against the new DLL after changing any pin.
#
# name | repository | commit | tag, for humans | licence files
sources='
ffmpeg|FFmpeg/FFmpeg|c76d21d928d5f6e10e3c7c896ce0c29681baacff|n8.1.4|COPYING.LGPLv2.1 LICENSE.md
freetype|freetype/freetype|631ee12ce7693c9ba9ea33f0235da99218045420|VER-2-15-0|LICENSE.TXT docs/FTL.TXT
fribidi|fribidi/fribidi|53ea4b3a5e8220b47eadb833f5c8fad4bfc0bf2b|v1.0.18|COPYING
harfbuzz|harfbuzz/harfbuzz|c2bc661cece7bfa8196d0e6e82902379e3ce321f|15.2.0|COPYING
libass|libass/libass|64ebcac709d949e6059bdacf5356c3af7848e8e5|0.17.5|COPYING
libplacebo|haasn/libplacebo|451d8ea5661c868562725e6500deda7fdd4e9a1e|v7.387.0|LICENSE
mpv|mpv-player/mpv|b985c3634ef056b185e3f13c7ac597b3611f5774|v0.42.0|LICENSE.LGPL Copyright
'

mkdir -p "$src" "$prefix" "$work/stamps"
export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig PKG_CONFIG_PATH=

fetch() { # name repo ref
    [ -e "$work/stamps/$1.src" ] && return
    rm -rf "${src:?}/$1"
    git init -q "$src/$1"
    git -C "$src/$1" fetch -q --depth 1 "https://github.com/$2" "$3"
    git -C "$src/$1" checkout -q FETCH_HEAD
    touch "$work/stamps/$1.src"
}

# Inside a step `set -e` has no effect, so its commands are chained with &&.
step() { # name command...
    local name=$1
    shift
    [ -e "$work/stamps/$name" ] && return
    echo "== $name"
    "$@" >"$work/$name.log" 2>&1 || { tail -40 "$work/$name.log"; exit 1; }
    touch "$work/stamps/$name"
}

cat >"$work/cross.ini" <<INI
[binaries]
c = '$host-gcc-posix'
cpp = '$host-g++-posix'
ar = '$host-ar'
strip = '$host-strip'
windres = '$host-windres'
dlltool = '$host-dlltool'
nm = '$host-nm'
pkg-config = 'pkg-config'
[host_machine]
system = 'windows'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
INI

meson_build() { # name options...
    local name=$1
    shift
    meson setup "$work/build/$name" "$src/$name" --wipe --cross-file "$work/cross.ini" \
        --prefix "$prefix" --libdir lib --buildtype release --default-library static \
        --prefer-static --auto-features disabled --wrap-mode nodownload "$@" &&
        ninja -C "$work/build/$name" -j "$jobs" install
}

# Everything is off unless listed, so the DLL has no network code, no video and no GPL parts.
build_ffmpeg() {
    mkdir -p "$work/build/ffmpeg" && cd "$work/build/ffmpeg" &&
    "$src/ffmpeg/configure" --prefix="$prefix" --cross-prefix="$host-" --cc="$host-gcc-posix" \
        --arch=x86_64 --target-os=mingw32 --pkg-config=pkg-config \
        --enable-static --disable-shared --disable-debug --disable-doc --disable-programs \
        --disable-autodetect --enable-w32threads --disable-network --disable-everything \
        --disable-gpl --disable-version3 --disable-nonfree \
        --enable-protocol=file \
        --enable-demuxer=aac,ac3,aiff,ape,asf,au,caf,dsf,dts,eac3,flac,iff,matroska,mov,mp3,mpc,mpc8,ogg,tak,truehd,tta,w64,wav,wv \
        --enable-decoder='aac,aac_latm,ac3,adpcm_ima_qt,adpcm_ima_wav,adpcm_ms,alac,ape,dca,dsd_lsbf,dsd_lsbf_planar,dsd_msbf,dsd_msbf_planar,eac3,flac,mlp,mp1float,mp2float,mp3float,mpc7,mpc8,opus,pcm_*,tak,truehd,tta,vorbis,wavpack,wmalossless,wmapro,wmav1,wmav2' \
        --enable-parser=aac,aac_latm,ac3,dca,flac,mlp,mpegaudio,opus,tak,vorbis \
        --enable-filter=abuffer,abuffersink,aformat,anull,aresample,volume &&
    make -j "$jobs" &&
    make install
}

build_libplacebo() {
    meson_build libplacebo -Ddemos=false &&
    # It has C++ inside, which its pkg-config file does not tell C programs that link it.
    sed -i '/^Libs:/ s/$/ -lstdc++/' "$prefix/lib/pkgconfig/libplacebo.pc"
}

build_mpv() {
    meson_build mpv --default-library shared \
        -Dgpl=false -Dlibmpv=true -Dcplayer=false -Dbuild-date=false \
        -Dgl=disabled -Dwasapi=enabled -Dwin32-threads=enabled \
        -Dc_link_args="-static" -Dcpp_link_args="-static"
}

while IFS='|' read -r name repo commit _ _; do
    [ -z "$name" ] || fetch "$name" "$repo" "$commit"
done <<<"$sources"
# Headers that libplacebo keeps as submodules. Vulkan itself is off, but its stubs need the types.
submodules='fast_float|fastfloat/fast_float|LICENSE-MIT
Vulkan-Headers|KhronosGroup/Vulkan-Headers|LICENSE.md'
submodule_commit() { git -C "$src/libplacebo" ls-tree HEAD "3rdparty/$1" | awk '{print $3}'; }
while IFS='|' read -r name repo _; do
    fetch "$name" "$repo" "$(submodule_commit "$name")"
    mkdir -p "$src/libplacebo/3rdparty/$name"
    cp -r "$src/$name/." "$src/libplacebo/3rdparty/$name/"
done <<<"$submodules"

step ffmpeg build_ffmpeg
step freetype meson_build freetype -Dzlib=internal
step fribidi meson_build fribidi -Ddocs=false -Dbin=false -Dtests=false
step harfbuzz meson_build harfbuzz -Dfreetype=enabled -Dsubset=disabled -Draster=disabled \
    -Dvector=disabled -Dgpu=disabled -Dtests=disabled -Dutilities=disabled
step libass meson_build libass -Ddirectwrite=enabled -Dasm=disabled
step libplacebo build_libplacebo
step mpv build_mpv

rm -rf "$dist"
mkdir -p "$dist/licenses"
cp "$prefix/bin/libmpv-2.dll" "$dist/"
"$host-strip" --strip-unneeded "$dist/libmpv-2.dll"
{
    echo "libmpv-2.dll was built by player/libmpv/build-windows.sh from these sources."
    echo
    while IFS='|' read -r name repo commit tag files; do
        [ -n "$name" ] || continue
        echo "$name $tag https://github.com/$repo/tree/$commit"
        for file in $files; do
            cp "$src/$name/$file" "$dist/licenses/$name-$(basename "$file")"
        done
    done <<<"$sources"
    while IFS='|' read -r name repo file; do
        echo "$name https://github.com/$repo/tree/$(submodule_commit "$name")"
        cp "$src/$name/$file" "$dist/licenses/$name-$file"
    done <<<"$submodules"
} >"$dist/SOURCES.txt"
"$here/check-license.sh" "$dist/libmpv-2.dll"
