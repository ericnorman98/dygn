#!/usr/bin/env bash
# Fetches the weather file of the BESTEST cases. It isn't stored here, because its terms aren't clear.
set -euo pipefail

name=USA_CO_Denver.Intl.AP.725650_TMY3
source=https://energyplus-weather.s3.amazonaws.com/north_and_central_america_wmo_region_4/USA/CO
sha256=434a76232cbfb4cf57dcb9b6e3329534aa5c0cd95c1d2d343bd18d06c0a6d860
target="$(dirname "$0")/../crates/dygn-core/tests/data/denver_725650_tmy3.epw"

mkdir -p "$(dirname "$target")"
curl --fail --silent --show-error --location --retry 5 --output "$target.part" "$source/$name/$name.epw"
echo "$sha256  $target.part" | sha256sum --check --quiet
mv "$target.part" "$target"
