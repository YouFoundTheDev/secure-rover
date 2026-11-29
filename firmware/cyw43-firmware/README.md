# CYW43 Firmware Blobs

These blobs are used by the current rover and station Wi-Fi builds.

They are included at compile time. Nothing is fetched at runtime.

Files kept in this folder:

- `43439A0.bin`
- `43439A0_clm.bin`
- `nvram_rp2040.bin`

The current rover and station firmware both load these assets when the `wifi`
feature is enabled.

Source:

- <https://github.com/embassy-rs/embassy/tree/main/cyw43-firmware>

This folder is intentionally small. Older duplicate NVRAM text files were
removed once the build path was stabilized around the current binary asset.
