# Rover Firmware

Unit A Raspberry Pi Pico 2 W firmware.

This crate is an Embassy/RP2350 firmware crate. It uses `rover-core` for the
packet format, state machine, threat scoring, telemetry, and motor safety
decisions.

Implemented task structure:

- motor control
- ultrasonic front sensing
- servo radar sweep
- telemetry publishing
- command validation
- LED and buzzer alerts
- SSD1306 OLED status rendering
- postcard telemetry serialization

Check:

```sh
cargo check --manifest-path firmware/rover/Cargo.toml --target thumbv8m.main-none-eabihf --no-default-features
```

Flash after connecting a Pico 2 W probe:

```sh
cd firmware/rover
cargo run --release
```

The `wifi` and `led-strip` features are intentionally optional until the final
CYW43 transport and WS2812 PIO wiring are validated on hardware.

Motor and driver bench test:

```sh
cd firmware/rover
cargo run --release --bin motor_test
```

This test cycles:

- all motors forward
- all motors reverse
- left side only
- right side only
- in-place spin left/right

Before running it:

- lift the rover off the table
- power the motors from the external motor supply, not from the Pico alone
- keep `GND` common between Pico and TB6612 boards
- verify `STBY` is wired to `GP11`
