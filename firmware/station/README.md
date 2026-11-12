# Control Station Firmware

Unit B Raspberry Pi Pico 2 W control-station firmware.

This crate is an Embassy/RP2350 firmware crate. It scans station controls,
builds command packets, applies software-only fault modes, receives telemetry,
and renders local OLED status.

Implemented task structure:

- button and potentiometer scanning
- command packet generation
- replay/loss/delay/spoof/flood configuration
- postcard telemetry serialization path
- SSD1306 OLED status rendering
- CYW43/embassy-net integration boundary

Check:

```sh
cargo check --manifest-path firmware/station/Cargo.toml --target thumbv8m.main-none-eabihf --no-default-features
```

Flash after connecting a Pico 2 W probe:

```sh
cd firmware/station
cargo run --release
```

The `wifi` feature is intentionally optional until SSID/static IP/certificate
storage and the final CYW43 transport are validated on hardware.
