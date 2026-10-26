# Glyph architecture

Glyph is a desktop messenger with a **hybrid architecture**:
- **Cloud mode** (`ChatType::CloudDirect`, `ChatType::CloudGroup`): provides reliable offline message delivery and real-time push subscriptions through `glyph-server` over QUIC (`glyph/sync/1`).
- **P2P mode** (`ChatType::P2PSecret`, voice and video calls): communicates directly between clients via [iroh](https://iroh.computer) QUIC connections (`glyph/secret/1`, `glyph/dm/1`, `glyph/call/1`), bypassing any server.

In all chat modes, application confidentiality is protected by **MLS (RFC 9420)** end-to-end encryption. The sync server stores and forwards only encrypted envelopes; it cannot inspect message contents. Relays operated by n0 are used only for NAT hole punching and forwarding encrypted QUIC packets.

```
┌────────────────────────────────────────────────────────────────────────┐
│  glyph (lawn-ui / gpui-transit / gpui)                                 │
│  shell, features (chat_list, chat_room, calls, settings), dialogs      │
└───────────────────────────────────▲────────────────────────────────────┘
                                    │ AppCommand / AppEvent
┌───────────────────────────────────┴────────────────────────────────────┐
│  glyph-core                                                            │
│  Session: identity + local store + P2P node + cloud sync coordination  │
└───────────▲───────────────────────▲────────────────────────▲───────────┘
            │                       │                        │
┌───────────┴───────────┐ ┌─────────┴─────────┐ ┌────────────┴───────────┐
│  glyph-net            │ │  glyph-store      │ │  glyph-sync            │
│  iroh Endpoint        │ │  local redb       │ │  QUIC sync client      │
│  DM / Secret streams  │ │  contacts, chats, │ │  live push subscriber  │
│  Calls (voice, video) │ │  messages, outbox │ └────────────▲───────────┘
│  iroh-gossip & blobs  │ └───────────────────┘              │
└───────────▲───────────┘                                    │ QUIC
            │ packed Cap'n Proto                             │ glyph/sync/1
┌───────────┴───────────┐ ┌───────────────────┐ ┌────────────▼───────────┐
│  glyph-protocol       │ │  glyph-crypto     │ │  glyph-server          │
│  schemas, codec, ids  │ │  Ed25519 identity │ │  ServerDb (PostgreSQL) │
│  chat & media types   │ │  MLS engine       │ │  push queue, key pkgs  │
└───────────────────────┘ └───────────────────┘ └────────────────────────┘
```

## Why these crate boundaries

- **protocol** defines schemas, IDs, types, and wire codecs without dependencies on GPUI, redb, or iroh. The wire format can be tested and versioned independently.
- **crypto** manages the single Ed25519 secret key (serving as both the iroh endpoint ID and envelope signing key), owns the OpenMLS crypto provider, verifies authenticated MLS senders, and manages `mls.redb` with migration tracking.
- **store** manages the client local `redb` database (contacts, chats, messages, outbox, settings, cursors).
- **net** handles P2P routing on the local iroh `Endpoint`: direct messages, secret chats, voice/video call media streams, gossip groups, and blob transfers.
- **sync** implements the QUIC client that connects to `glyph-server` over `glyph/sync/1` for push delivery, envelope polling, and key package uploads.
- **server** is the standalone sync server daemon: manages device registrations, stores encrypted envelopes, tracks chat sequence numbers, and handles real-time push subscriptions.
- **core** coordinates network, sync client, store, and MLS engine, exposing a clean command/event interface with lag recovery. The GPUI UI interacts solely with `glyph-core`.
- **glyph** contains the native desktop UI built with `lawn-ui`, `gpui-transit`, and `gpui` organized according to Feature-Sliced Design (FSD).

## Wire format & ALPNs

Every P2P message is an authenticated Cap'n Proto `Envelope`:

```
version || timestamp_ms || nonce || sender || signature || payload
```

`payload` is a packed Cap'n Proto `Payload` union (chat, ack, receipt, presence, typing, invite, MLS, call signaling, shared media sync, …). The Ed25519 signature covers a canonical byte representation excluding the signature itself.

Application confidentiality is guaranteed by **MLS (RFC 9420)** (`MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519`). Both 1:1 and group chats use MLS groups, carrying application payloads as `Payload::Mls` ciphertext. Decrypted messages strictly authenticate the MLS credential against the envelope sender.

### Protocol ALPNs:

| ALPN | Role | Transport |
|---|---|---|
| `glyph/sync/1` | Cloud envelope sync, real-time push, key package upload | Client ↔ Server QUIC stream |
| `glyph/secret/1` | Pure P2P Secret chats (never sent to server) | Peer ↔ Peer QUIC stream |
| `glyph/dm/1` | Direct 1:1 P2P messages and call signaling | Peer ↔ Peer QUIC stream |
| `glyph/call/1` | Voice, video call & shared media streams | Peer ↔ Peer QUIC stream |
| `iroh-gossip` | Group chat fanout (topic = chat id) | Gossip swarm |
| `iroh-blobs` | BLAKE3 media & file transfers | Iroh blobs store |

## Delivery models

Glyph supports two distinct delivery modes:

### 1. Cloud Mode (`ChatType::CloudDirect`, `ChatType::CloudGroup`)
* Addressed to `glyph-server` using the ticket in `GLYPH_SERVER_TICKET` or UI settings.
* When sending a message, the client packages the MLS ciphertext into a `ServerEnvelope` and sends it to `glyph-server`.
* The server writes the envelope to PostgreSQL, assigns a per-chat monotonic sequence number (`seq_id`) in the same transaction, and immediately pushes it over active subscription streams to online recipients.
* Recipients that were offline retrieve pending envelopes upon connecting using incremental `ChatCursor` requests.
* **Confidentiality**: The server only sees metadata (`chat_id`, `sender`, `timestamp_ms`, `seq_id`) and opaque MLS ciphertext. Plaintext is never exposed to the server.

### 2. P2P Secret Mode (`ChatType::P2PSecret`)
* Initiated by selecting **«Секретный P2P чат»** in the chat menu.
* Messages **completely bypass** `glyph-server` and are transmitted directly to the remote peer's iroh endpoint.
* If the remote peer is unreachable, the message waits in the local outbox table (`redb`) and is transmitted once a direct QUIC session is established.
* Messages are stored exclusively in local client storage.

## Calls (Voice, Video & Shared Media)

Calls operate directly peer-to-peer (1:1 and group calls) and do not route raw media through the sync server:
- **Signaling**: `Payload::CallInvite`, `CallAccept`, `CallReject`, and `CallHangup` travel over direct DM streams (`glyph/dm/1`).
- **Audio pipeline**: High-performance pure-Rust 48 kHz f32 Opus pipeline (`rusty-opus`) with Packet Loss Concealment (PLC) and Forward Error Correction (FEC) over native WASAPI (Windows) or `maudio` (Linux Wayland / macOS).
- **Video media**: Hardware-accelerated camera capture and streaming with dynamic quality adaptation (Auto, SD 480p, HD 720p, FHD 1080p).
- **Shared Media Session**: Synchronous peer-to-peer music and audio sharing over `glyph/call/1` with separate master/local volume controls (`SharedMediaPlayer`, `CallMediaSync`).

## Persistence

### Client (`~/.local/share/glyph/` or `GLYPH_DATA_DIR`):
```
identity.key        # Ed25519 secret (iroh endpoint ID + signatures)
mls/
  mls_signer.bin    # OpenMLS signature key pair
  mls.redb          # OpenMLS ratchet state, groups, and migration records
glyph.redb          # Contacts, chats, messages, outbox, sync cursors
settings.json       # UI theme, audio/video devices, server ticket
blobs/              # iroh-blobs filesystem store
```

### Server (`./glyph-server-data` or `DATA_DIR`):
```
identity.key        # Server Ed25519 secret and iroh endpoint ID
server.ticket       # Base32/ticket string for client connections
PostgreSQL          # Devices, key_packages, chat_sequences, envelopes (DATABASE_URL)
blobs/              # Server-hosted blobs
```

## UI runtime

GPUI owns the main UI thread. A multi-threaded Tokio runtime runs iroh networking, call pipelines, and sync workers. The layers communicate asynchronously via `async-channel` and `tokio::sync::mpsc`.
