#!/bin/sh
# Downloads a file unless it's there, and checks it: tools/fetch.sh <address> <its sha256> <file>
set -eu

if [ ! -e "$3" ] && ! curl --fail --output "$3" --show-error --silent "$1"; then
	rm -f "$3"
	exit 1
fi
echo "$2  $3" | sha256sum --check --quiet
