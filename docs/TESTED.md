# What was tested, and what was not

Version 1.0.0, December 2026. Everything here was tested on one Linux machine. **No real phone, Mac or Windows computer was used.** Try those before you give the app to a team.

| Platform | Built | Run | Not checked |
|---|---|---|---|
| Linux | deb, rpm, AppImage | deb and AppImage installed and opened on Ubuntu 24.04: set-up, closing to the tray, reopening | The rpm was not installed. No calls, because the system's web view has none. |
| Windows | Installer (x64) | The *engine* ran under Wine and exchanged messages and 64 MB files, with Persian names, with a Linux engine | The installer, the window, tray, notifications and calls on real Windows |
| Android | APK (arm64, armv7, x86-64) | Installed in an Android 14 emulator. The app's engine ran in its background service, came back by itself after being killed, exchanged messages and a 20 MB file with a Linux engine, and showed a notification | The app's window: the emulator's web view cannot run here (it also crashes on a plain page in Android's own viewer), so the phone interface was driven from a desktop browser. Real phones: battery savers, camera, calls |
| macOS | On GitHub only | No. The app's code passes the compiler's checks for macOS | Everything else. Needs a Mac or the GitHub workflow |
| iOS | On GitHub only, unsigned | No. The engine passes the compiler's checks for iOS; the Swift file only passed a syntax check | Everything else. Needs a Mac or the GitHub workflow |

The GitHub workflow has since built all five and run the engine tests on Linux, Windows and macOS, and the browser tests on Linux. That shows the macOS and iOS apps build, not that they work: nobody has opened them yet.

## Automatic tests

All pass on the final code.

- **Engine, 15 tests** with several real engines talking over real sockets: catching up from someone other than the sender, couriers, two devices of one person, recovery from the 24 words, removal from a group, a team key, an interrupted download continuing after a restart, members going on and off at random without losing a message.
- **Encryption, 2 tests.**
- **Interface, 35 checks** in Chromium, each person with an own engine: typing, replies, reactions, edits, files, pictures, voice, polls, mentions, rooms, a video call, search, linking a phone, courier ticks, recovery.

## Measurements

Four-core virtual machine, all engines on that one machine, so the network is not the limit. A real network will be the limit instead: about 110 MB/s on gigabit cable.

| | |
|---|---|
| Memory of the engine | about 11 MB, near zero processor time when idle |
| Desktop app with the window open | about 110 MB, plus about 256 MB for the system's web view (without a graphics card) |
| Desktop app with the window closed | about 110 MB; the web view is gone |
| 2 GB file to one receiver | 292 MB/s; the engine peaked at 21 MB of memory |
| 512 MB file to four receivers at once | 157 MB/s each |
| 30 devices: group message to everyone | 0.12 s for the first, 0.006 s for the next |
| Opening a chat with 20,000 messages | 2 ms in the engine |
