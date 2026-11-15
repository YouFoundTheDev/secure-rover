# Secure Autonomous Rover Under Simulated Electronic Warfare

Student embedded project built around a small autonomous rover, a separate
control station, and a browser dashboard.

The project has three layers:

- **Unit A - Rover**: motion, sensing, telemetry, local safety behavior
- **Unit B - Control Station**: physical controls, Wi-Fi AP, single command
  authority, rover link
- **Secure dashboard layer**: HTTPS dashboard bridge running on a laptop during
  development, talking to the station runtime

This repository contains the code that is currently working on the boards and
on the local dashboard bridge. It does not try to pretend every planned part is
 finished or production-ready.

## Current status

What is real now:

- rover firmware on Raspberry Pi Pico 2 W
- station firmware on Raspberry Pi Pico 2 W
- station AP + rover client Wi-Fi link
- UDP control packets from station to rover
- UDP telemetry packets from rover back to station
- shared packet/protocol logic in Rust crates
- HTTPS dashboard served by the local bridge process
- dashboard commands routed through the station, not directly to the rover
- station acting as the **single command authority**

What is still partial:

- the HTTPS dashboard runs through `crates/station-sim` on a laptop, not on the
  Pico station itself
- TLS uses a local self-signed certificate for development
- the current demo Wi-Fi setup uses static IPv4 addressing and no DHCP server
  on the station AP, so clients may need manual IPv4 config
- no ACK/retry/retransmit system on the rover link
- no public deployment or polished mobile app packaging yet

## Architecture

### Unit A - Rover

The rover firmware handles:

- motor output
- local patrol / hold / manual behavior
- ultrasonic front sensing
- servo radar sweep
- telemetry publishing
- command validation and resilience checks
- OLED / buzzer / LED status feedback

### Unit B - Control Station

The station firmware handles:

- local buttons and potentiometers
- authority over the rover command stream
- fault injection controls
- rover telemetry intake
- OLED status display
- Wi-Fi AP and embedded UDP link
- dashboard bridge packets in and out

### Secure dashboard layer

The browser talks to a local HTTPS service from `crates/station-sim`.

Despite the name, `station-sim` is currently used as the working secure
dashboard bridge/service in the development flow.

That service:

- serves the dashboard UI
- accepts browser commands over HTTPS
- forwards those commands to the station runtime
- receives station reports back
- displays rover/station telemetry in the browser

The important rule is:

`dashboard -> station authority -> rover`

The dashboard does **not** send direct rover commands anymore.

## Hardware used

Current hardware in the working path:

- 2 x Raspberry Pi Pico 2 W
  - one for the rover
  - one for the control station
- 2 x TB6612FNG motor driver boards
- 2 x HC-SR04 ultrasonic sensors
- MG90S servo
- SSD1306 OLED displays
- active buzzer
- station buttons and 2 potentiometers
- laptop or phone for the dashboard

## Software stack

- Rust
- Embassy executor / Embassy RP
- `embassy-net`
- `cyw43` + `cyw43-pio`
- `postcard`
- `heapless`
- `rustls`
- plain HTML / CSS / JavaScript for the dashboard

## Repository structure

```text
.
├── crates/
│   ├── rover-core/          # shared rover protocol/state/resilience logic
│   ├── station-core/        # shared station authority/runtime logic
│   └── station-sim/         # HTTPS dashboard bridge and local station service
├── dashboard/
│   └── static/              # browser UI assets
├── firmware/
│   ├── cyw43-firmware/      # Wi-Fi firmware blobs used by rover/station builds
│   ├── rover/               # Unit A firmware
│   └── station/             # Unit B firmware
├── scripts/
│   └── run_https_demo.sh    # local HTTPS dashboard helper
└── archive/
    └── old-experiments/     # older test/bring-up firmware kept out of the main path
```

## Build and flash

### Shared checks

```sh
cd /path/to/project-2026-YouFoundTheDev

cargo test -p rover-core
cargo check -p station-core
cargo check -p station-sim
```

### Rover build

```sh
cd firmware/rover
cargo build --release --features wifi --target thumbv8m.main-none-eabihf
```

### Rover flash

If your normal probe-based flow is configured:

```sh
cd firmware/rover
cargo run --release --features wifi
```

BOOTSEL / `picotool` fallback:

```sh
cd firmware/rover
picotool load -u -v -x -t elf target/thumbv8m.main-none-eabihf/release/rover-firmware
```

### Station build

```sh
cd firmware/station
cargo build --release --features wifi --target thumbv8m.main-none-eabihf
```

### Station flash

If your normal probe-based flow is configured:

```sh
cd firmware/station
cargo run --release --features wifi
```

BOOTSEL / `picotool` fallback:

```sh
cd firmware/station
picotool load -u -v -x -t elf target/thumbv8m.main-none-eabihf/release/station-firmware
```

## Running the secure dashboard bridge

Quick path:

```sh
cd /path/to/project-2026-YouFoundTheDev
./scripts/run_https_demo.sh
```

If `8443` is already busy, run it directly on another port:

```sh
cd /path/to/project-2026-YouFoundTheDev
cargo run -p station-sim -- --https --addr 127.0.0.1:9444 --cert certs/dashboard.crt --key certs/dashboard.key --token rover-2026-local
```

Open:

- `https://127.0.0.1:8443/`
- or `https://127.0.0.1:9444/`

Notes:

- the certificate is self-signed for local development
- browser HTTPS is real TLS via `rustls`
- the laptop must be on the station Wi-Fi AP if you want the bridge to reach the
  station firmware
- because the current demo AP setup has no DHCP server, the laptop may need a
  manual IPv4 address such as `192.168.4.10/24`

## Current control flow

### Rover link

`station firmware -> UDP control packets -> rover`

`rover -> UDP telemetry packets -> station firmware`

### Dashboard path

`browser -> HTTPS dashboard bridge -> station firmware -> rover`

`rover -> station firmware -> station report -> dashboard bridge -> browser`

Local station controls and browser controls both feed the same station runtime.
Only the station sends the authoritative rover packet stream.

## Demo flow

1. Flash station firmware with `--features wifi`.
2. Flash rover firmware with `--features wifi`.
3. Power the station first.
4. Power the rover second.
5. Confirm the station OLED shows the rover link coming up.
6. Test local station buttons and pots.
7. Connect the laptop to `SecureRover-B`.
8. Run the HTTPS dashboard bridge.
9. Open the dashboard and verify:
   - telemetry updates
   - mode changes
   - arm/disarm
   - e-stop
   - fault controls
   - manual drive pad

## Limitations and future work

- move the secure dashboard layer closer to the real station target
- replace the local self-signed cert flow with a cleaner deployment path
- improve dashboard polish and responsiveness
- clean up naming around `station-sim`
- add stronger bring-up and flashing docs inside the repo
- decide whether archived experiments should stay archived or be deleted later
