#!/bin/sh
# Builds linux.bin, our Linux for the dongle, in a folder that exists: linux/build.sh <folder> [<options file>...]
set -eu

here=$(dirname "$0")
folder=$(realpath "$1")
shift

# A name for all that goes into this build. An update tells two builds apart by it
version=$({ (cd "$here" && find . -type f -exec sha256sum {} + | sort); cat /dev/null "$@"; } |
	sha256sum | cut --characters=-12)
if [ "$(cat "$folder/version" 2>/dev/null)" = "$version" ]; then
	echo "$folder/linux.bin is up to date"
	exit
fi

export ARCH=arm
export CROSS_COMPILE="$folder/gcc-16.2.0-nolibc/arm-linux-gnueabi/bin/arm-linux-gnueabi-"
# Linux writes these into itself, where this PC's would go otherwise. A time without a zone changes with the PC's
export KBUILD_BUILD_HOST=carplay-dongle
export KBUILD_BUILD_TIMESTAMP="2026-12-22 UTC"
export KBUILD_BUILD_USER=FrogAi
export LOCALVERSION="-$version"

description=allwinner/sun8i-v831-ottocast-u2-air.dtb
source=$folder/linux-6.18.70

# <file under kernel.org's pub> <checksum>
unpack() {
	archive=$folder/${1##*/}
	if [ ! -e "$archive" ] && ! curl --fail --output "$archive" --show-error --silent \
		"https://cdn.kernel.org/pub/$1"; then
		rm -f "$archive"
		exit 1
	fi
	echo "$2  $archive" | sha256sum --check --quiet
	tar --directory="$folder" --extract --file="$archive"
}

rm -rf "$folder/linux.bin" "$folder/version" "$source"
# The newest on 2026-12-22, Linux's long-term version. The checksums are from kernel.org's signed lists, sha256sums.asc
unpack linux/kernel/v6.x/linux-6.18.70.tar.xz \
	92226180b2aebb92a50e71842f84d94d032ac5bbca38adbb9fd975ddeba4c31c
unpack tools/crosstool/files/bin/x86_64/16.2.0/x86_64-gcc-16.2.0-nolibc-arm-linux-gnueabi.tar.xz \
	c28250ae47fb5fb40ddbdfe509fc3c281d2a58fa71f28004bfb985eaec473981
cp -r "$here/source/." "$source"
patch --directory="$source" --quiet --strip=1 < "$here/changes.patch"

cat "$here/options" "$@" > "$source/asked"
make --directory="$source" --silent KCONFIG_ALLCONFIG=asked allnoconfig
# Linux leaves an option out without a word when it needs another one, or doesn't exist
if grep --invert-match "^#" "$source/asked" |
	grep --file="$source/.config" --fixed-strings --invert-match --line-regexp >&2; then
	echo "Linux left out the options above. Each needs another option too, or has the wrong name" >&2
	exit 1
fi

make --directory="$source" --jobs=4 --silent "$description" zImage
"${CROSS_COMPILE}gcc" -c -o "$source/start.o" "$here/start.S"
"${CROSS_COMPILE}objcopy" -O binary "$source/start.o" "$source/start.bin"
cat "$source/start.bin" "$source/arch/arm/boot/zImage" "$source/arch/arm/boot/dts/$description" > "$folder/linux.bin"
echo "$version" > "$folder/version"
