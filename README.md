# linak-ctrl

Control a LINAK sit-stand desk over Bluetooth from a Linux system tray icon: current height, saved heights in one click, fine adjustment.

## Usage

### Requirements

- A Linux desktop whose panel shows StatusNotifierItem (AppIndicator) icons. The app uses no toolkit, only D-Bus:
  - KDE Plasma, Cinnamon, Budgie, LXQt: works out of the box;
  - GNOME: needs the [AppIndicator](https://extensions.gnome.org/extension/615/appindicator-support/) extension (enabled by default on Ubuntu);
  - XFCE: add the Status Notifier plugin to the panel;
  - MATE: add the Ayatana indicator applet;
  - sway, Hyprland and other tiling WMs: a bar with a SNI tray, such as waybar's `tray` module.

  Panels that only support the legacy XEmbed tray won't show the icon.
- BlueZ (installed by default on Fedora, Ubuntu…).
- A LINAK desk with a Bluetooth control box (the models driven by the LINAK Desk Control app).
- To build from source only: Rust (`cargo`), plus `libdbus-1-dev` (Debian, Ubuntu) or `dbus-devel` (Fedora).

### Install

Download the archive for your architecture (`x86_64` or `aarch64`) from the [releases page](https://github.com/jvermillard/linak-ctrl/releases), then:

```sh
tar xzf linak-ctrl-v*-x86_64-linux.tar.gz
cd linak-ctrl-v*-x86_64-linux
./install.sh
```

The binaries need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 and later). To build from source instead: `make install`.

The binary goes to `~/.local/bin/linak-ctrl` and starts at every login (XDG autostart, honored by GNOME, KDE, XFCE and most desktops; with a tiling WM, launch it from its config). To start it right away: `~/.local/bin/linak-ctrl &`.

To upgrade, install the new version the same way and restart the app. Uninstall: `./install.sh --uninstall` (or `make uninstall`).

### Pair the desk

Pairing is done once.

1. Turn off Bluetooth on your phone or close the LINAK app: the desk accepts a single connection at a time.
2. Hold the Bluetooth button on the control box until the blue LED blinks.
3. Within 30 seconds, find the desk's address and pair it:

```sh
bluetoothctl devices | grep -i desk        # e.g. "Device AA:BB:CC:DD:EE:FF DESK 1162"
bluetoothctl pair AA:BB:CC:DD:EE:FF
bluetoothctl trust AA:BB:CC:DD:EE:FF
```

The app then finds the desk on its own.

### The menu

Click the icon to open the menu:

| Item | Action |
| --- | --- |
| Height: 74.7 cm | Current height (and target during a move) |
| Sit — 74.7 cm | Moves the desk to this height; ● marks the current height, → the target in progress |
| ■ Stop | Shown during a move |
| ▲ / ▼ 1 cm, 5 cm | Step adjustment |
| Save … to ▸ | Saves the current height to one of the desk's 3 memory slots |
| Reconnect | Shown when the desk is disconnected |
| Quit | Stops the desk, then quits |

On the icon itself:

- **mouse wheel**: moves up or down in small steps (5 mm per notch);
- **middle click**: stops the desk.

Saved heights are the desk's own memory slots: they are shared with the physical buttons and the mobile app.

### Safety

The desk stops on its own if it receives no command for about 250 ms: if the app crashes or Bluetooth drops, it stops. The app also aborts a move that lasts more than 40 s or makes no progress for 1.5 s.

### Configuration

`~/.config/linak-ctrl/config.toml` is created on first launch:

```toml
# address = "AA:BB:CC:DD:EE:FF"   # set it if auto-detection fails
height_offset_mm = 620           # real height when the desk is fully down
preset_names = ["Sit", "Stand", "Memory 3"]
scroll_step_mm = 5               # 0 disables the mouse wheel
```

To calibrate, measure the height with a tape and correct `height_offset_mm` by the difference. Restart the app after editing.

### Troubleshooting

| Symptom | Likely cause |
| --- | --- |
| "busy (phone connected?) or out of range" | The phone app holds the connection: turn off its Bluetooth, then "Reconnect" |
| "no LINAK desk found" | Desk not paired or too far; set `address` in the config |
| The icon doesn't show | The panel has no StatusNotifierItem host: enable the AppIndicator extension on GNOME, or the panel's tray/indicator plugin elsewhere |
| The phone can't connect anymore | linak-ctrl holds the connection: quit it |

Verbose logs: `RUST_LOG=linak_ctrl=debug linak-ctrl`.

## Development

### Commands

```sh
cargo run            # run a debug build (quit the installed one first)
make test            # protocol unit tests
make build           # optimized binary
make install         # install + autostart
```

### Release

1. Bump `version` in `Cargo.toml`, run `cargo build` to update `Cargo.lock`, commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.

The `Release` GitHub Action (`.github/workflows/release.yml`) then runs the tests, builds `x86_64` and `aarch64` binaries on Ubuntu 22.04 and publishes a GitHub release with one `.tar.gz` per architecture (binary, `install.sh`, `.desktop` file, README, license) and its SHA-256. It fails if the tag doesn't match the `Cargo.toml` version.

### Architecture

One Rust binary, two tokio tasks talking over channels:

```
 ┌─────────────┐  Command (mpsc)   ┌─────────────┐   BLE (BlueZ / D-Bus)   ┌──────┐
 │ tray.rs     │ ────────────────► │ desk.rs     │ ◄─────────────────────► │ desk │
 │ icon + menu │ ◄──────────────── │ connection, │                         └──────┘
 │ (ksni, SNI) │  DeskState (watch)│ movement    │
 └─────────────┘                   └─────────────┘
```

| File | Role |
| --- | --- |
| `src/protocol.rs` | UUIDs, command encoding, height and memory decoding. Pure, no I/O, tested |
| `src/desk.rs` | Desk discovery, connection, reconnection, movement loop |
| `src/tray.rs` | StatusNotifierItem icon and menu (dbusmenu) via `ksni` |
| `src/config.rs` | Reads and creates `config.toml` |
| `src/main.rs` | Wiring, clean stop on Ctrl-C / SIGTERM |
| `spec/MRD.md` | Product requirements |

### Protocol

Reference: [better-desk-control's protocol.md](https://github.com/sandro-salzmann/better-desk-control/blob/main/docs/protocol.md). Key points:

- The `99fa…` characteristics are spread over several services (`0001`, `0010`, `0020`, `0030`): look in all of them.
- Movement: `47 00` (up) or `46 00` (down) on `…0002`, **repeated every 200 ms**; stop with `ff 00` then `01 80`.
- Height: notifications on `…0021`, `u16` LE in 0.1 mm above the lowest position, then an `i16` speed.
- DPG channel `…0011`: query `7f <cmd> 00`, write `7f <cmd> 80 <payload>`; replies arrive as notifications `01 <len> <payload>`.
- Memory slots: commands `89`, `8a`, `8b`; payload `<valid> lo hi`.
- User id: command `86`, payload `<valid> <16 bytes>`. **The desk silently ignores UP/DOWN until the client's id is marked valid** (first byte `01`): on every connect, `desk.rs` reads it and writes it back with `01` if needed. This is not in protocol.md; it matches what [linak-controller](https://github.com/rhyst/linak-controller) does. Right after pairing the desk accepts moves anyway, which hides the problem until the first reconnection.

The desk's own move-to-target (`…0031`) is broken on the documented firmware. `desk.rs` therefore drives the move itself: it sends up or down, watches the height and stops before the target. The stop margin (6 mm initially) adapts after each move from the measured overshoot; it is not saved between runs.

### Known limitations

- A tray menu can't handle press-and-hold: no "hold to move" button, the mouse wheel replaces it.
- One desk at a time.

## License

[GNU AGPL v3](LICENSE) or any later version (`AGPL-3.0-or-later`).
