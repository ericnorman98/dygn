#!/usr/bin/env bash
# Starts the program, fails if it closes by itself, and takes a picture of the screen.
set -euo pipefail

"$1" &
program=$!
sleep 15
import -window root "$2"
kill "$program" # fails when the program has already closed
