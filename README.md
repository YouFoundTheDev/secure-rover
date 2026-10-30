# Secure Autonomous Rover Under Simulated Electronic Warfare

Working software-first implementation for the two-node rover project. The code
is structured so the protocol and resilience logic are tested on the laptop
before the hardware-specific Embassy tasks are added for the Pico 2 W boards.

## What is implemented

- `crates/rover-core`: shared Rust protocol, command packet encoding/decoding,
  anti-replay validation, timeout detection, threat scoring, motor output
  limiting, telemetry updates, and rover state transitions.
- `crates/station-sim`: local control station server with dashboard hosting,
  command API, fault injection, telemetry API, event log, integrated HTTPS mode
  using Rustls, and a software rover loop.
- `dashboard/static`: browser dashboard with live telemetry, radar rendering,
  manual controls, e-stop, reset, and fault controls.
- `firmware/rover` and `firmware/station`: embedded firmware entry-point
  sketches that show how Unit A and Unit B reuse the tested `rover-core`
  protocol and safety logic.

## Run locally

```sh
cargo test
cargo check -p rover-core --no-default-features
cargo run -p station-sim -- --scenario
```

Start the local control station:

```sh
cargo run -p station-sim
```

Then open:

<http://127.0.0.1:8787/>

HTTPS mode:

```sh
./scripts/run_https_demo.sh
```

Then open:

<https://127.0.0.1:8443/>

The script creates a local self-signed certificate under `certs/` and starts
the station directly in Rustls HTTPS mode.

You can also run HTTPS explicitly:

```sh
cargo run -p station-sim -- --https --addr 127.0.0.1:8443 --cert certs/dashboard.crt --key certs/dashboard.key
```

## Demo flow

1. Open the dashboard.
2. Use the arrow controls to command manual drive.
3. Switch to `Patrol` to see the rover state change.
4. Enable `Replay`, `Flood`, `Spoof`, `Loss`, or `Delay`.
5. Watch `UNDER_ATTACK` and `SAFE_MODE` transitions in telemetry and events.
6. Press `Reset` to return to a clean simulated station state.

The current implementation deliberately uses only software-defined packet
faults. It does not do RF interference or real jamming.
