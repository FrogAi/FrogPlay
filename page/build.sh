#!/bin/sh
# Draws what our page on the car's screen is put together from, and its icons, in the folder named page of a folder that
# exists: page/build.sh <folder>
set -eu

here=$(dirname "$0")
folder=$(realpath "$1")

version=$("$here/../tools/name.sh" "$here")
if [ "$(cat "$folder/page/version" 2>/dev/null)" = "$version" ]; then
	echo "$folder/page is up to date"
	exit
fi

rm -rf "$folder/page"
mkdir "$folder/page"

# The newest on 2026-12-24, in the collection that has all its weights in one file
font=https://raw.githubusercontent.com/google/fonts/dbfdcd6cf817c18d0ea706577a40d9c490f2d821/ofl/inter
"$here/../tools/fetch.sh" "$font/Inter%5Bopsz%2Cwght%5D.ttf" \
	29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031 "$folder/inter.ttf"

(
	cd "$here"
	cargo run --locked --quiet --release -- "$folder/inter.ttf" "$folder/page"
)
echo "$version" > "$folder/page/version"
