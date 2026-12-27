#!/bin/sh
# Builds TDLib as static libraries with the LLVM C++ runtime, into build/tdlib. It takes a few
# minutes on 24 cores, once. No prebuilt archive has this version yet.
# Change COMMIT together with vendor/tdlib-rs/tl/api.tl: the bindings are generated from that.
set -eu

COMMIT=61f2c63ee8aa0020f00d1d937b3eefb47a466767 # 1.8.73
OPENSSL=3.5.4
OPENSSL_SHA256=967311f84955316969bdb1d8d4b983718ef42338639c621ec4c34fddef355e99

out=$PWD/build/tdlib
work=${TDLIB_WORK:-$PWD/build/tdlib-build}
mkdir -p "$work"
cd "$work"
export CC=clang CXX=clang++
# TDLib's biggest files take about 2 GB of memory each to compile.
jobs=$(awk -v cores="$(nproc)" '/MemAvailable/ { n = int($2 / 2097152); if (n > cores) n = cores; print (n < 1 ? 1 : n) }' /proc/meminfo)

# TDLib doesn't build with the OpenSSL 4 of Fedora 45.
if [ ! -f ssl/lib64/libssl.a ]; then
    curl -fsSL -o openssl.tar.gz \
        "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL/openssl-$OPENSSL.tar.gz"
    echo "$OPENSSL_SHA256  openssl.tar.gz" | sha256sum -c -
    rm -rf openssl-src
    mkdir openssl-src
    tar xzf openssl.tar.gz -C openssl-src --strip-components=1
    (
        cd openssl-src
        ./Configure linux-x86_64-clang --prefix="$work/ssl" --libdir=lib64 \
            --openssldir=/etc/pki/tls no-shared no-tests no-docs no-apps no-module
        nice make -s -j"$jobs"
        make -s install_dev
    )
fi

[ -d td ] || git clone -q https://github.com/tdlib/td td
git -C td checkout -q "$COMMIT"
linker='-stdlib=libc++ -fuse-ld=lld'
cmake -S td -B out -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS=-stdlib=libc++ \
    -DCMAKE_EXE_LINKER_FLAGS="$linker" -DCMAKE_SHARED_LINKER_FLAGS="$linker" \
    -DOPENSSL_ROOT_DIR="$work/ssl" -DOPENSSL_USE_STATIC_LIBS=ON \
    -DZLIB_LIBRARY=/usr/lib64/libz.a -DCMAKE_INSTALL_LIBDIR=lib
# Not the benchmarks and tests of the default target.
nice ninja -C out -j"$jobs" tdjson tdjson_static tdclient

rm -rf "$out"
cmake --install out --prefix "$out" >/dev/null
rm -rf "$out"/lib/*.so* "$out"/lib/cmake "$out"/lib/pkgconfig
cp ssl/lib64/libssl.a ssl/lib64/libcrypto.a /usr/lib64/libz.a "$out/lib/"
