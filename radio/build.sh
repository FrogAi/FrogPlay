#!/bin/sh
# Builds what the radio needs beside our Linux, its firmware and the hotspot program, in the folder named radio of a
# folder that exists: radio/build.sh <folder>. PATH needs Zig 0.17.1
set -eu

here=$(dirname "$0")
folder=$(realpath "$1")

version=$("$here/../tools/name.sh" "$here")
if [ "$(cat "$folder/radio/version" 2>/dev/null)" = "$version" ]; then
	echo "$folder/radio is up to date"
	exit
fi

compiler="zig cc -mcpu=cortex_a7 -target arm-linux-musleabihf"
# The newest on 2026-12-22
firmware=https://gitlab.com/kernel-firmware/linux-firmware/-/raw/20261124
hostapd=hostapd-2.12.2
libnl=libnl-tiny-40493a655d8caa2ccf5206dde1e733abe2920432
rules=wireless-regdb-2026.09.03

rm -rf "$folder/$hostapd" "$folder/$libnl" "$folder/$rules" "$folder/radio"
mkdir -p "$folder/radio/firmware/rtl_bt" "$folder/radio/firmware/rtw88"

# The archives' names are also the folders inside them. kernel.org's signed list has the checksum of the rules, and
# Buildroot's of hostapd. The rest are of the files as they were on 2026-12-22, when kernel.org had the same firmware
"$here/../tools/fetch.sh" "https://w1.fi/releases/$hostapd.tar.gz" \
	f5288647328d761c618929a5b3f012ab534bbaaff597975f4f53332126e31f44 "$folder/$hostapd.tar.gz"
"$here/../tools/fetch.sh" "https://codeload.github.com/openwrt/libnl-tiny/tar.gz/${libnl#libnl-tiny-}" \
	a3f0456006b72352f0ccc9a653eb2428a03bc3ff3c6987a858b0c060ac19b181 "$folder/$libnl.tar.gz"
"$here/../tools/fetch.sh" "https://cdn.kernel.org/pub/software/network/wireless-regdb/$rules.tar.xz" \
	b22e0901227b820cd1c280abe681a15b773a5103a5e10dc442e94ebb34cbf58d "$folder/$rules.tar.xz"
for archive in "$hostapd.tar.gz" "$libnl.tar.gz" "$rules.tar.xz"; do
	tar --directory="$folder" --extract --file="$folder/$archive"
done

"$here/../tools/fetch.sh" "$firmware/rtl_bt/rtl8821cs_fw.bin" \
	3baa2eeaa43c959054687a67771e7435e73b2ff3e79dfb765121d8b7dc719391 "$folder/radio/firmware/rtl_bt/rtl8821cs_fw.bin"
"$here/../tools/fetch.sh" "$firmware/rtw88/rtw8821c_fw.bin" \
	2ef409bc418549fcf294061dd0cae1fc22fd9da79b60524950b25de18732f3f0 "$folder/radio/firmware/rtw88/rtw8821c_fw.bin"
# The collection has this file for the RTL8821CS too, under another name
"$here/../tools/fetch.sh" "$firmware/rtl_bt/rtl8761b_config.bin" \
	6ddeb15f23588053e00cb08d25588bd7cf98d60fa93d9478efcef4ae8064a7ac \
	"$folder/radio/firmware/rtl_bt/rtl8821cs_config.bin"
cp "$folder/$rules/regulatory.db" "$folder/radio/firmware"

(
	cd "$folder/$libnl"
	$compiler -Iinclude -Os -c ./*.c
	zig ar rcs libnl-tiny.a ./*.o
)
cp "$here/hostapd.options" "$folder/$hostapd/hostapd/.config"
# hostapd asks PKG_CONFIG where the library is, and gets it from these flags in place of that
make --directory="$folder/$hostapd/hostapd" --jobs=4 --silent CC="$compiler" EXTRA_CFLAGS="-I$folder/$libnl/include -Os" \
	LDFLAGS="-L$folder/$libnl -s -static" PKG_CONFIG=true hostapd
cp "$folder/$hostapd/hostapd/hostapd" "$folder/radio"
echo "$version" > "$folder/radio/version"
