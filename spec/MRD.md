# MRD — linak-ctrl: control a LINAK desk from the GNOME bar

2026-12-11

linak-ctrl is a small Linux app that drives a LINAK sit-stand desk over Bluetooth Low Energy from a GNOME tray icon, without reaching for the phone.

## Context and problem

Today the desk is driven by its physical buttons or the official LINAK Desk Control mobile app. There is no official Linux client. Taking out the phone to change height is annoying enough that people end up not doing it.

The desk's BLE protocol (LINAK DPG) has been publicly reverse-engineered ([protocol.md, better-desk-control](https://github.com/sandro-salzmann/better-desk-control/blob/main/docs/protocol.md)). A native client is therefore feasible with no extra hardware or SDK.

## Target user and use cases

The target user runs Linux with GNOME, sits at a LINAK desk, and switches between sitting and standing several times a day. They already have a system tray (AppIndicator extension) and don't want yet another window.

| Use case | Trigger | Expected result |
| --- | --- | --- |
| Go to a saved height | Wants to stand up or sit down | Two clicks: open the menu, pick the height; the desk moves there on its own |
| Fine-tune | Height almost right | Move up or down by a few millimetres to a few centimetres |
| Save a height | Found a new comfortable position | The current height replaces one of the memory slots |
| Know the height | Check a position, compare | Current height readable in cm in the menu |
| Stop a move | Obstacle, wrong click | Immediate stop |

## Functional requirements

Version 1 covers four things: see the height, go to a saved height, save one, adjust by hand.

| ID | Requirement | Priority |
| --- | --- | --- |
| F1 | Show the current height in cm (to the mm), updated continuously during a move | Must |
| F2 | List saved heights with their name and value in cm | Must |
| F3 | Move the desk to a saved height in one click, with no action needed during the move | Must |
| F4 | Save the current height to a chosen memory slot | Must |
| F5 | Move up or down manually in steps (1 cm and 5 cm) | Must |
| F6 | Stop any move in progress, at any time | Must |
| F7 | Move up or down continuously while a control is held | Should |
| F8 | Find and connect to the desk automatically, then reconnect after a drop | Must |
| F9 | Show the connection state (searching, connecting, connected, disconnected or held by another device) | Must |
| F10 | Calibrate the displayed height against a real measurement (offset in mm) | Must |
| F11 | Rename saved heights ("Sit", "Stand"…) | Should |

Saved heights are the desk's internal memory slots. They therefore stay in sync with the physical buttons and the mobile app.

## User experience requirements

The app lives only in a tray icon; everything happens from its menu, with no window.

- The bar shows only the icon, no height: you're sitting at the desk, you can see it.
- The icon is dimmed while the desk is not connected.
- Clicking the icon opens the menu, in this order:
    1. the current height (and the target during a move);
    2. saved heights, click = the desk goes there; a mark shows the one the desk is at;
    3. "Stop", shown only during a move;
    4. up or down by 1 cm or 5 cm;
    5. "Save current height to" a memory slot;
    6. "Quit".
- The mouse wheel over the icon moves the desk in small steps; middle click stops it.
- Labels are in English, heights in cm with one decimal (72.4 cm).

A tray menu can't hold a button down: every click closes it. F7 is therefore covered by the mouse wheel; a real hold-to-move button would need a small dedicated window.

## Non-functional requirements

A motorized desk can crush an object or a cable: a move must never continue unless the app actively decides so.

| ID | Requirement | Target |
| --- | --- | --- |
| N1 | If the app crashes or Bluetooth drops, the desk stops on its own | ≤ 250 ms (desk's dead-man timer) |
| N2 | An automatic move aborts if it lasts too long | 40 s maximum |
| N3 | A move aborts if the height stops changing | 1.5 s without change |
| N4 | Quitting the app stops the desk first | Always |
| N5 | Stop accuracy on a saved height | ± 5 mm |
| N6 | Delay between the click and the desk starting | < 500 ms once connected |
| N7 | Automatic reconnection after a drop | Retry every 10 s |
| N8 | Idle footprint | No visible CPU use; a single process |
| N9 | No data leaves the machine | No network access |

## Technical constraints and protocol

The app is a single Rust binary that talks to BlueZ and publishes a StatusNotifierItem icon; no GNOME extension needs to be written.

- Platform: Linux, GNOME (tested on GNOME Shell 51), BlueZ 5.x, AppIndicator extension already installed.
- Language: Rust, with bluer (BlueZ), ksni (icon and menu) and tokio.
- Configuration: a TOML file in `~/.config/linak-ctrl/` (desk address, calibration offset, slot names, wheel step).

What the protocol imposes ([protocol.md](https://github.com/sandro-salzmann/better-desk-control/blob/main/docs/protocol.md)):

- Moving up or down requires resending the command every 200 ms. Without it, the desk stops after about 250 ms (this is what guarantees N1).
- The desk's built-in move-to-target stops after about 5 mm on the documented firmware. The app therefore drives the move itself: it sends up or down, watches the height (about 20 readings per second) and stops a little before the target to absorb momentum.
- The desk has 3 memory slots, readable and writable over Bluetooth.
- Height arrives in tenths of a mm above the lowest position; converting to cm relies on an offset of about 620 mm, to be calibrated.

Observed on the reference desk (`DESK 1162`):

- The desk must be paired (Bluetooth button on the control box, blinking blue LED); connecting without pairing fails.
- It accepts a single connection at a time: if the phone is connected, the app can't connect.
- Its name is upper-case (`DESK 1162`); name detection ignores case.
- The characteristics are spread over four services (`99fa0001`, `99fa0010`, `99fa0020`, `99fa0030`), not one.
- The desk silently ignores UP/DOWN from a client whose DPG user id (`7f 86`) is not marked valid. Right after pairing it accepts moves anyway; after a reconnection it did not. The app marks the id valid on every connect; once done, the desk keeps it across reconnections.

## Out of scope

Version 1 is a control tool, nothing more.

- Reminders, timers or notifications to alternate sitting and standing.
- Sitting or standing time statistics.
- Showing the height in the bar.
- Several desks at once.
- Environments other than GNOME, macOS, Windows.
- More than 3 saved heights (stored app-side).
- Desk firmware updates.

## Assumptions to validate and open questions

Four points remain to be settled with the real desk.

- [x] Does the desk start on the up/down command alone, or does it need a wake-up command first, like some LINAK desks? No wake-up needed, but the client's user id must be registered (see above).
- [ ] Is the built-in move-to-target also broken on this firmware? If it works, it could replace app-driven moves.
- [x] Is an empty memory slot signalled by a first byte of 0 in the reply? Yes: slot 3 read as empty, slots 1 and 2 read as 74.7 and 107.5 cm.
- [ ] Does the 620 mm offset match a tape measurement?
- [ ] Does wheel-up actually move the desk up with the AppIndicator extension?
- [ ] Is the mouse wheel enough for continuous adjustment (F7), or is a window with real hold-to-move buttons needed?

## Acceptance criteria

Version 1 is accepted when all these tests pass on the real desk.

- [x] At launch, the paired desk is found and connected with no configuration in under 20 s.
- [ ] The displayed height matches a tape measurement within ± 5 mm after calibration.
- [x] Clicking a saved height brings the desk within ± 5 mm of the target, in both directions. Measured on 1 cm steps: -0.7 mm up, +1.2 mm down.
- [ ] Saving a height from the menu also makes it available on the desk's physical buttons.
- [ ] The ±1 cm and ±5 cm steps and the mouse wheel move the desk in the right direction.
- [ ] "Stop", middle click and "Quit" stop the desk in under 500 ms.
- [ ] Killing the process during a move stops the desk in under 500 ms.
- [ ] Turning the desk off and on again: the app reconnects on its own in under 30 s. (A disconnection forced from the PC reconnects in about 12 s and moves work afterwards.)
