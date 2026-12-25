#!/bin/sh
# Builds the ArcaOS and OS/2 programs on Linux, into os2/build.
#
#   sh build.sh          weather.exe, weatherpm.exe
#   sh build.sh linux    the same code as Linux programs, for the tests
#
# Needs curl, patch and zip. Open Watcom and the Mbed TLS source are downloaded once;
# set WATCOM or MBEDTLS to use copies you already have.
set -e
cd "$(dirname "$0")"
here=$(pwd)
out=$here/build
jobs=${JOBS:-4}
mkdir -p "$out"

MBEDTLS_VERSION=3.6.5
OW_URL=https://github.com/open-watcom/open-watcom-v2/releases/download/Current-build/ow-snapshot.tar.xz
MBEDTLS_URL=https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-$MBEDTLS_VERSION/mbedtls-$MBEDTLS_VERSION.tar.bz2

if [ -z "$MBEDTLS" ]; then
    MBEDTLS=$out/mbedtls-$MBEDTLS_VERSION
    if [ ! -f "$MBEDTLS/patched" ]; then
        curl -fsSL "$MBEDTLS_URL" | tar xj -C "$out"
        patch -s -p1 -d "$MBEDTLS" < tools/mbedtls-watcom.patch
        touch "$MBEDTLS/patched"
    fi
fi

# What an HTTPS client needs, and nothing else. The settings in
# tls/mbedtls/mbedtls_config.h come before the ones Mbed TLS has itself.
tls="aes asn1parse asn1write base64 bignum bignum_core bignum_mod bignum_mod_raw block_cipher
chacha20 chachapoly cipher cipher_wrap constant_time ctr_drbg ecdh ecdsa ecp ecp_curves
entropy entropy_poll error gcm md oid pem pk pk_ecc pk_wrap pkparse platform platform_util
poly1305 rsa rsa_alt_helpers sha1 sha256 sha512 ssl_ciphersuites ssl_client ssl_msg ssl_tls
ssl_tls12_client x509 x509_crt"
common="json data net roots system"
gui="canvas fonts theme icons ui"

files() {   # the C files of the given names
    for n in $tls; do echo "$MBEDTLS/library/$n.c"; done
    for n in "$@"; do echo "$here/src/$n.c"; done
}

if [ "$1" = linux ]; then
    o=$out/linux
    mkdir -p "$o"
    flags="-std=gnu99 -O1 -g -Wall -Wextra -fsanitize=address,undefined"
    inc="-I$here/tls -I$MBEDTLS/include -I$MBEDTLS/library"
    export flags inc o
    files $common $gui cli | xargs -P "$jobs" -I{} sh -c \
        'n=$(basename {} .c); gcc $flags $inc -c {} -o "$o/$n.o" || exit 255'
    link() { exe=$1; shift; l=""; for n in $tls "$@"; do l="$l $o/$n.o"; done
             gcc $flags -o "$o/$exe" $l -lm; }
    gcc $flags -c tests/test.c -o "$o/test.o"
    gcc $flags -c tests/shot.c -o "$o/shot.o"
    link test $common test
    link weather $common cli
    link shot $common $gui shot
    exit
fi

if [ -z "$WATCOM" ]; then
    WATCOM=$out/watcom
    if [ ! -f "$WATCOM/ready" ]; then
        mkdir -p "$WATCOM"
        curl -fsSL "$OW_URL" | tar xJ -C "$WATCOM" ./binl64 ./binw ./h ./lib386
        touch "$WATCOM/ready"
    fi
fi
export WATCOM PATH="$WATCOM/binl64:$PATH" INCLUDE="$WATCOM/h:$WATCOM/h/os2"
o=$out/os2
mkdir -p "$o"
# -6r: a Pentium Pro, which is what ArcaOS asks for, and the register calling
# convention. With the stack one, C names would clash with those in TCPIP32.DLL.
flags="-bt=os2 -bm -6r -ox -za99 -zq -w2 -wcd=202 -wcd=136"
inc="-i=$here/tls -i=$MBEDTLS/include -i=$MBEDTLS/library"
export flags inc o
files $common $gui cli pm | xargs -P "$jobs" -I{} sh -c \
    'n=$(basename {} .c); wcc386 $flags $inc -fo="$o/$n.obj" {} || exit 255'
link() {    # program, system, names
    exe=$1 system=$2
    shift 2
    {
        echo "system $system"
        echo "name $out/$exe"
        echo "option quiet, map=$o/$exe.map, stack=256k"
        for n in $tls "$@"; do echo "file $o/$n.obj"; done
    } > "$o/$exe.lnk"
    wlink "@$o/$exe.lnk"
}
link weather.exe os2v2 $common cli
link weatherpm.exe os2v2_pm $common $gui pm
wrc -q -bt=os2 -r -i="$WATCOM/h/os2" -fo="$o/weatherpm.res" src/weatherpm.rc
wrc -q -bt=os2 "$o/weatherpm.res" "$out/weatherpm.exe"

version=$(sed -n 's/^#define VERSION "\(.*\)"/\1/p' src/version.h)
pack=$out/Weather
mkdir -p "$pack/licenses"
cp "$out/weather.exe" "$out/weatherpm.exe" "$pack/"
sed 's/$/\r/' readme.txt > "$pack/readme.txt"
sed 's/$/\r/' ../LICENSE > "$pack/licenses/weather.txt"
for f in licenses/*.txt; do sed 's/$/\r/' "$f" > "$pack/$f"; done
rm -f "$out/Weather-ArcaOS-$version.zip"
(cd "$out" && zip -q -r -X "Weather-ArcaOS-$version.zip" Weather)
ls -l "$out"/*.exe "$out"/*.zip
