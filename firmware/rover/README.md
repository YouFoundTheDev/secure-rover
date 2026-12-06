# Rover Firmware

Firmware for **Unit A**, the rover Pico 2 W.

This crate is the embedded runtime that drives the rover hardware and reuses
the shared protocol and resilience logic from `crates/rover-core`.

## What it currently does

- receives validated command packets from the station
- applies link timeout / replay / anomaly handling
- drives motors
- reads front distance
- sweeps the radar servo
- publishes telemetry
- keeps local safety behavior alive if the station link is missing
- renders status on the rover OLED
- drives buzzer / LED feedback used by the current runtime

## Build

```sh
cd firmware/rover
cargo check --target thumbv8m.main-none-eabihf --features wifi
cargo build --release --target thumbv8m.main-none-eabihf --features wifi
```

## Flash

If your usual probe-based setup is working:

```sh
cd firmware/rover
cargo run --release --features wifi
```

If you are using BOOTSEL:

```sh
cd firmware/rover
picotool load -u -v -x -t elf target/thumbv8m.main-none-eabihf/release/rover-firmware
```

## Notes

- the Wi-Fi path is behind the `wifi` feature
- the rover still keeps its local/offline behavior when the station is absent
- older bench tests and bring-up binaries were moved out of the main path into
  `archive/old-experiments/`
