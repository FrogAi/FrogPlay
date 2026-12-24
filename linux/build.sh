#!/bin/sh
# Builds linux.bin, our Linux for the dongle, with the first program that it starts inside, and the folder modules, its
# radio's drivers, in a folder that exists: linux/build.sh <folder> <first program> [<options file>...]
set -eu

here=$(dirname "$0")
folder=$(realpath "$1")
init=$2
shift 2

# A name for all that goes into this build. An update tells two builds apart by it
version=$("$here/../tools/name.sh" "$here" "$init" "$@")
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
release=6.18.70
source=$folder/linux-$release

# <file under kernel.org's pub> <checksum>
unpack() {
	archive=$folder/${1##*/}
	"$here/../tools/fetch.sh" "https://cdn.kernel.org/pub/$1" "$2" "$archive"
	tar --directory="$folder" --extract --file="$archive"
}

rm -rf "$folder/installed" "$folder/linux.bin" "$folder/modules" "$folder/version" "$source"
# The newest on 2026-12-22, Linux's long-term version. The checksums are from kernel.org's signed lists, sha256sums.asc
unpack "linux/kernel/v6.x/linux-$release.tar.xz" \
	92226180b2aebb92a50e71842f84d94d032ac5bbca38adbb9fd975ddeba4c31c
unpack tools/crosstool/files/bin/x86_64/16.2.0/x86_64-gcc-16.2.0-nolibc-arm-linux-gnueabi.tar.xz \
	c28250ae47fb5fb40ddbdfe509fc3c281d2a58fa71f28004bfb985eaec473981
cp -r "$here/source/." "$source"
cp "$init" "$source/usr/init"
patch --directory="$source" --quiet --strip=1 < "$here/changes.patch"

cat "$here/options" "$@" > "$source/asked"
make --directory="$source" --silent KCONFIG_ALLCONFIG=asked allnoconfig
# Linux leaves an option out without a word when it needs another one, or doesn't exist
if grep --invert-match "^#" "$source/asked" |
	grep --file="$source/.config" --fixed-strings --invert-match --line-regexp >&2; then
	echo "Linux left out the options above. Each needs another option too, or has the wrong name" >&2
	exit 1
fi

make --directory="$source" --jobs=4 --silent "$description" modules zImage
cat "$source/arch/arm/boot/zImage" "$source/arch/arm/boot/dts/$description" > "$folder/linux.bin"

make --directory="$source" --silent INSTALL_MOD_PATH="$folder/installed" INSTALL_MOD_STRIP=1 modules_install
mkdir "$folder/modules"
# In the order they load, each behind what it needs. Ottocast's U-Boot holds the radio's Bluetooth off, and its Wi-Fi
# can't start until hci_uart has turned that on. The drivers ask for the encryption by its name while they run, and
# Linux can't load it then without a modprobe. In a variable first, since a pipe would hide that one is missing
modules=$(for name in aes_generic ccm cmac ctr ecdh_generic hci_uart rfcomm rtw88_8821cs; do
	modprobe --config=/dev/null --dirname="$folder/installed" --set-version="$release$LOCALVERSION" --show-depends "$name"
done)
number=10
for module in $(echo "$modules" | sed --quiet "s/^insmod //p" | awk '!seen[$0]++'); do
	cp "$module" "$folder/modules/$number-${module##*/}"
	number=$((number + 1))
done
echo "$version" > "$folder/version"
