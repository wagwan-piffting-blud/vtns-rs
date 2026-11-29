#!/bin/sh
# Build vtpaul for macOS as ONE universal binary (Apple silicon + Intel), sign
# it with the Developer ID and notarize it. The steps are shared by every
# engine and live in ttsbuild/build_macos.common.sh, which explains
# them; this file holds what is vtpaul's own: its signing identity, notary
# key and checks.
# Runs on a Mac; build_targets.ps1 drives it over ssh from Linux.
#
#     sh build_macos.sh                build, sign, check both slices, notarize
#     sh build_macos.sh --no-check     skip the slice check
#     sh build_macos.sh --no-notarize  sign only
#     sh build_macos.sh --no-sign      leave the linker's ad-hoc signature

set -eu

# ---- per-app -----------------------------------------------------------------

APP=vtpaul
IDENT=vtpaul
CRATE_DIR=.
CARGO_SEL="--bin vtpaul"
TARGET_CACHE=vtpaul-target
MACOS_MIN=11.0

# By SHA-1, not name: the expiring G1 and the new G2 Developer ID Application
# certificates share a name, and codesign refuses an ambiguous one.
SIGN_ID=303D624AEF460613E64D9F807DBB15B7939369B9
NOTARY_KEY_ID=RF5UGDDCG8
NOTARY_ISSUER=cf1db9e5-65cc-4af6-a1a5-a6516e4b1d88
NOTARY_KEY="$HOME/Desktop/AuthKey_RF5UGDDCG8.p8"

# rust-toolchain.toml pins the compiler, so it goes in before anything asks it
# for targets. The remaps make the binary path-free and, unsigned,
# byte-reproducible; a signed one after `codesign --remove-signature` differs
# in one byte per slice, __LINKEDIT's vmsize, which signing grows and removal
# keeps.
app_env() {
    rustup toolchain install >/dev/null
    sysroot=$(rustc --print sysroot)
    export RUSTFLAGS="--remap-path-prefix=$sysroot=/rustc-sysroot --remap-path-prefix=$ROOT=vtpaul --remap-path-prefix=$HOME=~"
}

# $1 the signed universal binary, $2 the slices this Mac can run.
# Every voice through every slice; the SHA256s must agree. build_targets.ps1
# -Check holds both slices to the Windows reference as well.
app_check() {
    work=$(mktemp -d)
    TMPS="$TMPS $work"
    data="$ROOT/../all_voices"
    printf '%s' "The National Weather Service in Norman has issued a severe thunderstorm warning for Cleveland County until 5:45 PM CDT." > "$work/p0.txt"
    printf '%s' "On 10/07/2026 the total was \$1,234.56; call 1-800-555-0199 or write to wx@example.gov." > "$work/p1.txt"
    printf '%s' "Hola a todos. El servicio meteorologico nacional ha emitido un aviso de tormenta severa." > "$work/p2.txt"
    fail=0
    for c in paul:0 paul:1 kate:0 kate:1 julie:0 julie:1 james:0 james:1 violeta:2 paul04:0 paul04:1; do
        v=${c%:*}
        i=${c#*:}
        d=$data
        voice=$v
        if [ "$v" = paul04 ]; then
            d="$data/2004_paul"
            voice=paul
        fi
        for s in $2; do
            arch -$s "$1" --data "$d" --voice $voice -o "$work/$s-$v-$i.wav" -f "$work/p$i.txt"
        done
        if [ "$2" != "x86_64" ] && \
           [ "$(shasum -a 256 < "$work/arm64-$v-$i.wav")" != "$(shasum -a 256 < "$work/x86_64-$v-$i.wav")" ]; then
            echo "$v/p$i: arm64 and x86_64 slices differ" >&2
            fail=1
        fi
    done
    [ $fail = 0 ] || return 1
    echo "slices agree on all phrases"
}

# ---- end per-app -------------------------------------------------------------

ROOT=$(cd "$(dirname "$0")" && pwd -P)
. "$ROOT/ttsbuild/build_macos.common.sh"
