# Control Station Firmware

Firmware for **Unit B**, the control station Pico 2 W.

This crate is the embedded station runtime that sits between local controls,
the dashboard bridge, and the rover.

## What it currently does

- reads local buttons and potentiometers
- runs the station command authority logic
- accepts dashboard bridge commands over Wi-Fi
- builds the single authoritative rover control stream
- receives rover telemetry
- forwards station reports back to the dashboard bridge
- renders station status on the OLED
- hosts the embedded Wi-Fi AP used by the rover link

## Build

```sh
cd firmware/station
cargo check --target thumbv8m.main-none-eabihf --features wifi
cargo build --release --target thumbv8m.main-none-eabihf --features wifi
```

## Flash

If your usual probe-based setup is working:

```sh
cd firmware/station
cargo run --release --features wifi
```

If you are using BOOTSEL:

```sh
cd firmware/station
picotool load -u -v -x -t elf target/thumbv8m.main-none-eabihf/release/station-firmware
```

## Notes

- the station is the single command authority for the rover
- local controls and dashboard controls both feed the same station runtime
- the browser dashboard does **not** talk directly to the rover
- the HTTPS dashboard service still runs on the laptop through
  `crates/station-sim`
