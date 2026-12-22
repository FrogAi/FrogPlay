#!/bin/sh
# Builds linux.bin, our Linux for the dongle, in a folder that exists: linux/build.sh <folder> [<options file>...]
set -eu

export ARCH=arm
export CROSS_COMPILE=arm-linux-gnueabihf-
# Linux writes these into itself, where this PC's would go otherwise. A time without a zone changes with the PC's
export KBUILD_BUILD_HOST=carplay-dongle
export KBUILD_BUILD_TIMESTAMP="2026-12-19 UTC"
export KBUILD_BUILD_USER=FrogAi

here=$(dirname "$0")
folder=$1
shift

description=allwinner/sun8i-v831-ottocast-u2-air.dtb
source=$folder/linux-6.18.69
archive=$source.tar.xz

# The newest long-term version on 2026-12-19. Its checksum is from kernel.org's signed list, sha256sums.asc
if [ ! -e "$archive" ] && ! curl --fail --output "$archive" --show-error --silent \
	https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.18.69.tar.xz; then
	rm -f "$archive"
	exit 1
fi
echo "c69bc4aeda5eb41d8b150b2a019b9fdddffb6286c772ff6631a88c1f42c93a04  $archive" | sha256sum --check --quiet

rm -rf "$folder/linux.bin" "$source"
tar --directory="$folder" --extract --file="$archive"
cp -r "$here/source/." "$source"
patch --directory="$source" --quiet --strip=1 < "$here/changes.patch"

cat "$here/options" "$@" > "$source/asked"
make --directory="$source" --silent KCONFIG_ALLCONFIG=asked allnoconfig
# Linux leaves an option out without a word when it needs another one, or doesn't exist
if grep --invert-match "^#" "$source/asked" |
	grep --file="$source/.config" --fixed-strings --invert-match --line-regexp >&2; then
	echo "These options aren't set" >&2
	exit 1
fi

make --directory="$source" --jobs=4 --silent "$description" zImage
"${CROSS_COMPILE}gcc" -c -o "$source/start.o" "$here/start.S"
"${CROSS_COMPILE}objcopy" -O binary "$source/start.o" "$source/start.bin"
cat "$source/start.bin" "$source/arch/arm/boot/zImage" "$source/arch/arm/boot/dts/$description" > "$folder/linux.bin"
