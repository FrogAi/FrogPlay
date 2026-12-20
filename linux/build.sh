#!/bin/bash
# Builds the dongle's Linux in the folder it's given: start.S, then zImage, then the hardware description.
# A file of options to add, such as a test's, can follow the folder
set -eu

# From kernel.org's signed list, https://cdn.kernel.org/pub/linux/kernel/v6.x/sha256sums.asc
CHECKSUM=c69bc4aeda5eb41d8b150b2a019b9fdddffb6286c772ff6631a88c1f42c93a04
DESCRIPTION=allwinner/sun8i-v831-ottocast-u2-air.dtb
FOLDER=$(realpath "$1")
OURS=$(realpath "$(dirname "$0")")
VERSION=6.18.69

export ARCH=arm
export CROSS_COMPILE=arm-linux-gnueabihf-
export KCONFIG_ALLCONFIG=$FOLDER/linux-$VERSION.config

# Linux writes these into itself, so the same source and compiler always give the same file, with nothing of the PC's
export KBUILD_BUILD_HOST=carplay-dongle
export KBUILD_BUILD_TIMESTAMP=2026-12-19
export KBUILD_BUILD_USER=FrogAi

cat "$OURS/config" "${@:2}" > "$KCONFIG_ALLCONFIG"

cd "$FOLDER"
[ -f linux-$VERSION.tar.xz ] || curl -fO --remove-on-error https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz
echo "$CHECKSUM linux-$VERSION.tar.xz" | sha256sum -c

rm -rf linux-$VERSION linux.bin
tar -xf linux-$VERSION.tar.xz
cd linux-$VERSION

cp -r "$OURS"/new/* .
patch -p1 < "$OURS/changes.patch"

make -s allnoconfig
# An option that needs another one is left out without a word
if grep "^CONFIG" "$KCONFIG_ALLCONFIG" | grep -vxFf .config; then
    echo "These options aren't set"
    exit 1
fi

make -j4 -s zImage $DESCRIPTION

${CROSS_COMPILE}gcc -c -o start.o "$OURS/start.S"
${CROSS_COMPILE}objcopy -O binary start.o start.bin
cat start.bin arch/arm/boot/zImage arch/arm/boot/dts/$DESCRIPTION > ../linux.bin
