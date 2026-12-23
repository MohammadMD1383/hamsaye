# Hamsaye

*[فارسی](README.fa.md)*

A messenger for one network, without a server. The devices of a team are the server: they find each other, keep each other's messages safe, and send files directly to one another. Windows, Linux, macOS, Android and iOS.

![A conversation](docs/screenshots/chat.png)

## What it does

- **Nothing to install centrally, no accounts.** Open it, type a name, see who is around.
- **One person, many devices.** A new device joins with a short one-time code and gets the history.
- **Messages do not get lost.** Whatever a device missed comes from *any* device that has it, not only the sender. If two people are never online together, a colleague's device carries the message in a sealed envelope it cannot open.
- **Files without flooding.** A file is offered first and fetched only by those who want it, in pieces, from everyone who already has some. Interrupted downloads continue.
- **What you expect of a modern messenger.** Groups, channels, public rooms, replies, reactions, edits, polls, mentions, pins, voice messages, voice and video calls, screen sharing, disappearing and scheduled messages, search in Persian and English, light and dark themes.
- **Light.** The engine uses about 11 MB of memory. On the desktop, closing the window frees the interface and keeps the engine.
- **A way back.** 24 words restore an identity when every device is lost; colleagues' devices bring the shared history back.

## Parts

| Folder | What it is |
|---|---|
| `crates/core` | The engine, in Rust: identity, encryption, sync, couriers, files, discovery |
| `crates/node` | The engine without a window, for an always-on office computer |
| `crates/mobile` | The engine as a library for Android and iOS |
| `ui` | The one interface for all platforms, in Svelte |
| `app` | The desktop app, with Tauri |
| `mobile/android`, `mobile/ios` | The phone apps |
| `e2e` | Browser tests with several real engines |

## Documents

- [How it works](docs/PROTOCOL.md): the protocol, and what it does and does not protect
- [Building](docs/BUILDING.md) for each platform
- [What was tested](docs/TESTED.md), and what was not

MIT licence. [Work of others](docs/THIRD_PARTY.md).
