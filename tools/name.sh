#!/bin/sh
# Prints a name for all that goes into a build, 12 digits of a checksum over it: tools/name.sh <folder> [<file>...]
set -eu

folder=$1
shift

{ (cd "$folder" && find . -type f -exec sha256sum {} + | sort); cat /dev/null "$@"; } | sha256sum |
	cut --characters=-12
