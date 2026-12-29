#!/usr/bin/env bash
# Starts the program and takes a picture of the screen. Fails if the program closes by itself or
# draws nothing.
set -euo pipefail

"$1" &
program=$!
sleep 15
import -window root "$2"
kill "$program" # fails when the program has already closed

# An empty screen has one colour. The program's first page has about 13,000, most of them in its text.
colours="$(identify -format %k "$2")"
if ((colours < 1000)); then
    echo "The program drew nothing: the picture has only $colours colours" >&2
    exit 1
fi
