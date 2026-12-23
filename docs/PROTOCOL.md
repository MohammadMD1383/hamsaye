# How Hamsaye works

## People and devices

A person is an Ed25519 **root key**. It is made from 24 words, and only the first device holds it. The root key signs the list of the person's **devices**; each device has its own signing key. Adding a device changes the list, removing one marks it revoked. Lists only grow, so two copies can always be merged.

A new device joins with an eight-character code. Both sides prove they know it with SPAKE2, so somebody listening cannot try codes offline. Five wrong tries or ten minutes end the code.

Two people can compare a safety number to be sure no one stands between them.

## Conversations are signed logs

There is no central order. In every chat each device writes its own **log**: entry 1, 2, 3 and so on. An entry carries the hash of the previous one and a signature, so nobody can change, drop or insert one unseen. The content is encrypted *before* it enters the log (XChaCha20-Poly1305 with a key per chat). The key changes when a member is removed. Edits, reactions, votes and deletions are entries too, and every device works out the same result from the same entries.

What a device has is a short list: device A up to 41, device B up to 17. Two devices compare lists and send what the other is missing. It does not matter who wrote it, so **any member can bring any other up to date**.

## Couriers

When a member who should receive something is away, up to three connected colleagues who are *not* in the chat get a copy of the encrypted entries. They cannot read them. When the person appears the courier hands them over and deletes its copy. A courier keeps things for 14 days and at most 256 MB, and can be turned off in Settings, Network.

The tick on a message shows this: a clock while it is only here, a small parcel while a courier has it, one tick when some members' devices have it, two when all do, and a coloured pair when it was read.

## Files

A message carries only a reference: name, size, and a BLAKE3 hash. The receiver asks connected devices who has the file, takes the list of piece hashes, checks it against the reference, and fetches 1 MiB pieces from up to six sources at once. Each piece is checked. Whoever has some pieces already serves them, so a file for a group spreads through the group instead of leaving the sender once per person. Small images and voice notes are fetched automatically (up to 10 MB, adjustable).

## Finding each other

Devices announce themselves by UDP multicast and broadcast (port 45918) and by Bonjour (`_hamsaye._tcp`), and tell each other about devices they know. Where the network blocks all of that, type an address or scan the subnet in Settings, Network. Connections are TCP, port 45917 or the next free one.

Every connection is encrypted with Noise (XXpsk0). The pre-shared key comes from the **team key**. Without one set, everybody on the network can see each other's names. With one, only people who typed the same key can connect at all.

## The interface

The engine serves the interface on the loopback address only. Every start creates a new secret, and requests without it, or from another web page, are refused. Received files are never run in the interface.

## What it protects, and what it does not

- Someone listening on the network sees that devices talk, how much and when, not what they say.
- A courier learns which chat id and which person an envelope is for, not its content.
- **Data on the device is not encrypted by Hamsaye.** Use the system's disk encryption (BitLocker, FileVault, LUKS; phones have it on).
- **There is no forward secrecy inside a chat.** The connection has it, but a stolen device holds the keys to the history that is on it. That is the price of letting any device restore any other.
- A deleted or expired message disappears from every device that cooperates. Nothing can force a changed program to forget.
- People are who they say they are on first contact. Compare safety numbers where it matters.
- No outside security audit has been made.
- Calls work inside one network. There is no relay for networks that forbid direct traffic between devices.
- **iOS stops apps in the background.** An iPhone receives while the app is open and catches up at once when it opens. Apple allows no other way without its push server.
