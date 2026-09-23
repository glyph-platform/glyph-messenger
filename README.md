# Glyph

Peer-to-peer messenger. No application server. Clients find each other by
public key (iroh), talk over QUIC, and encode every payload with Cap'n Proto.

```
cargo run -p glyph
```

## What you get

- **1:1 chats** over a dedicated iroh protocol (`glyph/dm/1`)
- **Group chats** (iroh-gossip fanout, MLS membership)
- **MLS (RFC 9420)** end-to-end encryption for 1:1 and groups
- **Voice calls** over `glyph/call/1` (16 kHz PCM, signaling on the DM stream)
- **Media** (images, files) via iroh-blobs (BLAKE3)
- **Profile** — name, bio, status, avatar
- **Invite tickets** (`glyph1:…`) instead of phone numbers or emails
- **Local history** in redb
- **Native UI** in [gpui-kit](https://gpui-kit.com) (gpui-component)

Relays operated by n0 are used for hole punching. They forward encrypted
QUIC packets and cannot read messages.

## Two local users

```bash
# terminal 1
GLYPH_DATA_DIR=/tmp/glyph-a cargo run -p glyph

# terminal 2
GLYPH_DATA_DIR=/tmp/glyph-b cargo run -p glyph
```

In the first window click **copy invite ticket**. In the second window click
**+ add**, paste the ticket, send a message.

Shortcuts: `Ctrl-N` add contact, `Ctrl-G` new group, `Ctrl-Shift-C` copy ticket, `Ctrl-,` profile, `Ctrl-Shift-,` settings, `Ctrl-U` attach file, `Ctrl-Shift-E` call, `Ctrl-Q` quit. Click **group** in the sidebar, name the room, pick contacts. Members must be online once so their MLS key packages can be collected.

Settings (gear in the sidebar, or `Ctrl-Shift-,`) has **Appearance** (theme, font size, radius, shadows) and **Data** (local folder, backup/restore of `settings.json`).

## Workspace

| Crate | Responsibility |
|---|---|
| `glyph-protocol` | Cap'n Proto schemas, ids, codec, tickets |
| `glyph-crypto` | Ed25519 identity (also the iroh endpoint key) |
| `glyph-store` | redb: contacts, chats, messages, outbox |
| `glyph-net` | iroh endpoint, DM handler, gossip, blobs |
| `glyph-core` | session façade the UI talks to |
| `glyph` | gpui-kit (gpui-component) application |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Requirements

- Rust 1.91+ (stable)
- `capnp` 1.0+ (`capnproto` package) for schema codegen
- Linux: Wayland or X11, a system UI font (DejaVu / Noto / Liberation)
- GPU driver with Vulkan/OpenGL suitable for GPUI

## Releases & Automated Builds

Pre-built binaries for Linux (`x86_64`) and Windows (`x86_64`) are automatically published to [glyph-messenger/glyph-release](https://github.com/glyph-messenger/glyph-release/releases):
- **Pre-releases**: automatically published on every push to the `main` branch.
- **Stable releases**: automatically published on pushes to `release` branches or version tags.

## Protocol versioning

The Cap'n Proto schema lives in `crates/glyph-protocol/schemas/glyph.capnp`.
New fields must be added with new ordinals. `PROTOCOL_VERSION` in the
envelope is independent of schema evolution and is bumped only for
breaking handshake rules.

## License

MIT OR Apache-2.0
