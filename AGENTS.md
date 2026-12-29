# Dygn

Hourly energy calculation for buildings, for Swedish HVAC engineers on Windows. Independent program:
its own name, looks, texts and data. Never bring in material from VIP-Energy or other products.

| Crate | Holds |
| --- | --- |
| `crates/dygn-core` | Model, physics, rules (BFS 2026:9), files. Knows nothing about the interface |
| `crates/dygn-app` | GPUI interface, report and export |
| `crates/dygn-smhi` | Reads SMHI's open data: for the climate builder, and for an actual year in the program |
| `tools/climate-builder` | Makes `crates/dygn-core/data/climate` from SMHI's open data |

`site/` is the website, published from `main`. `tools/film/make.sh` films the real program for it.

## Rules

- Never guess a value or drop it silently. Input is checked in `validate.rs`, and only there.
- What goes in equals what comes out: a new heat flow goes into `ZoneHour`, `Balance` and
  `flows.rs`. Tests fail when one is missing.
- A change in the physics must keep `tests/bestest.rs` within its ranges. Never widen a range to pass.
- Swedish on screen, always from `locales/sv.yml`; English in code; SI units in names (`flow_l_s`).
- Project files from older versions must still open.

## Check

```sh
tools/fetch-test-weather.sh   # once: the weather file of the BESTEST cases isn't stored here
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p dygn-app --example screens -- arbete/screens   # draws every page: look at them
```

## Release

Raise the version in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, commit, and push a
tag such as `v0.2.0`. The tag must equal the version. The workflow tests, starts and packs the program
for Windows and Linux; the website always links to the latest release.
