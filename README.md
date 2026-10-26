# Glyph Messenger

Desktop messenger with a hybrid delivery architecture: **Cloud Sync** for reliable offline message delivery and **P2P Secret mode** for purely direct peer-to-peer communication, voice, and video calls.

Clients talk over [iroh](https://iroh.computer) QUIC connections, encode payloads with Cap'n Proto, and protect messages with MLS (RFC 9420) end-to-end encryption.

```bash
cargo run -p glyph-messenger
```

## What you get

- **Cloud chats (1:1 & Groups)** synced via `glyph-server` (`glyph/sync/1`) with offline delivery and real-time push
- **Secret P2P chats** (`glyph/secret/1`) that bypass any server and store data strictly on endpoints
- **Voice & Video calls** over `glyph/call/1` (16 kHz PCM audio, camera video streaming up to 1080p)
- **MLS (RFC 9420)** end-to-end encryption for both cloud and P2P chats (servers only relay ciphertext)
- **Media transfer** (images, video, files) via iroh-blobs (BLAKE3)
- **Profile** — name, bio, status, avatar
- **Invite tickets** (`glyph1:…`) for contacts and sync server connection
- **Local history** in redb
- **Native UI** in [lawn-ui](https://github.com/os-medusa/lawn-ui) (FigCraft Luma Neutral design system)

Relays operated by n0 are used for hole punching. They forward encrypted
QUIC packets and cannot read messages.

## Running Glyph

### 1. (Optional) Run the Sync Server

To enable offline message delivery and cloud synchronization:

```bash
docker compose --env-file deploy/postgres/.env -f deploy/postgres/compose.yaml up -d
export DATABASE_URL='postgresql://glyph:<password>@127.0.0.1:5432/glyph'
cargo run -p glyph-server
```

Create `deploy/postgres/.env` from `.env.example` first. The server applies its
database schema on startup and generates a connection ticket in
`glyph-server-data/server.ticket`. For the Orange Pi production setup, see
[`docs/deployment/orange-pi-postgresql.md`](docs/deployment/orange-pi-postgresql.md).

### 2. Run Clients

Two local users on the same machine:

```bash
# terminal 1
GLYPH_DATA_DIR=/tmp/glyph-a cargo run -p glyph-messenger

# terminal 2
GLYPH_DATA_DIR=/tmp/glyph-b cargo run -p glyph-messenger
```

To connect clients to your sync server, set `GLYPH_SERVER_TICKET="glyph1:…"` or enter the ticket in the app's **Settings → Network / Server**.

In the first window click **copy invite ticket**. In the second window click
**+ add**, paste the ticket, send a message. You can also start a **Secret P2P chat** or initiate a **voice/video call** from the chat header.

Shortcuts: `Ctrl-N` add contact, `Ctrl-G` new group, `Ctrl-Shift-C` copy ticket, `Ctrl-,` profile, `Ctrl-Shift-,` settings, `Ctrl-U` attach file, `Ctrl-Shift-E` call, `Ctrl-Q` quit.

## Workspace

| Crate | Responsibility |
|---|---|
| `glyph-protocol` | Cap'n Proto schemas, ids, codec, tickets, chat/call types |
| `glyph-crypto` | Ed25519 identity (iroh endpoint key), MLS engine |
| `glyph-store` | redb: contacts, chats, messages, outbox, cursors |
| `glyph-net` | iroh endpoint, DM/secret router, gossip, blobs, calls |
| `glyph-sync` | QUIC sync client for communication with `glyph-server` |
| `glyph-server` | Iroh QUIC sync server: PostgreSQL (SeaORM) envelope store, push streams, blobs |
| `glyph-core` | Session façade coordinating sync, net, store, and UI |
| `glyph` | Native UI application built with lawn-ui (FigCraft Luma design system) |

See [Architecture Guide](docs/architecture/ARCHITECTURE.md) and [Documentation Hub](docs/README.md).

## Requirements

- Rust 1.91+ (stable)
- `capnp` 1.0+ (`capnproto` package) for schema codegen
- Linux: Wayland or X11, a system UI font (DejaVu / Noto / Liberation)
- GPU driver with Vulkan/OpenGL suitable for GPUI

## Releases & Automated Builds

Pre-built binaries for Linux (`x86_64`) and Windows (`x86_64`) are automatically published to [glyph-platform/glyph-release](https://github.com/glyph-platform/glyph-release/releases):
- **Pre-releases**: automatically published on every push to the `main` branch.
- **Stable releases**: automatically published on pushes to `release` branches or version tags.

## Protocol versioning

The Cap'n Proto schema lives in `crates/glyph-protocol/schemas/glyph.capnp`.
New fields must be added with new ordinals. `PROTOCOL_VERSION` in the
envelope is independent of schema evolution and is bumped only for
breaking handshake rules.

## License

MIT OR Apache-2.0
