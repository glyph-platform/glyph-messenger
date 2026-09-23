# Glyph architecture

Glyph is a **serverless** messenger. Two (or more) clients talk to each other
over [iroh](https://iroh.computer) QUIC connections. There is no application
server, no message store in the cloud, and no account database. The public n0
relays are used only for NAT traversal and encrypted packet forwarding; they
cannot read Glyph payloads.

```
┌──────────────────────────────────────────────────────────┐
│  glyph (gpui-kit / gpui-component)                       │
│  window, theme, composer, chat list                      │
└──────────────────────────▲───────────────────────────────┘
                           │ AppCommand / AppEvent
┌──────────────────────────┴───────────────────────────────┐
│  glyph-core                                              │
│  Session: identity + store + node coordination           │
└──────────▲───────────────────────────────▲───────────────┘
           │                               │
┌──────────┴──────────┐         ┌──────────┴──────────┐
│  glyph-net          │         │  glyph-store        │
│  iroh Endpoint      │         │  redb               │
│  DM protocol        │         │  contacts, chats,   │
│  gossip rooms       │         │  messages, outbox   │
│  iroh-blobs         │         └─────────────────────┘
└──────────▲──────────┘
           │ packed Cap'n Proto
┌──────────┴──────────┐         ┌─────────────────────┐
│  glyph-protocol     │         │  glyph-crypto       │
│  schemas + codec    │         │  Ed25519 identity   │
│  tickets, ids       │         │  envelope signatures│
└─────────────────────┘         └─────────────────────┘
```

## Why these crate boundaries

- **protocol** has no iroh/gpui/redb. The wire format can be tested and
  versioned on its own. Future clients (mobile, CLI, another UI toolkit)
  depend only on this crate plus crypto.
- **crypto** owns the single Ed25519 key that is *both* the iroh endpoint
  id and the application signing key. One identity, no key-mapping layer.
- **store** is the local source of truth. Networking never writes the
  database directly; `glyph-core` does, so sync and UI invariants stay in
  one place.
- **net** is a protocol router on a single iroh `Endpoint`. Adding a new
  ALPN (calls, rooms v2, …) is a new handler, not a rewrite.
- **core** is the only crate the UI talks to. The GPUI window never sees QUIC.

## Wire format

Every message is a packed Cap'n Proto `Envelope`:

```
version || timestamp_ms || nonce || sender || signature || payload
```

`payload` is itself a packed Cap'n Proto `Payload` union (chat, ack,
presence, typing, invite, MLS, …). The signature is Ed25519 over a canonical
byte string that **excludes** the signature field, so gossip peers cannot
impersonate a sender.

Application confidentiality is **MLS (RFC 9420)** via OpenMLS
(`MLS_128_DHKEMX25519_CHACHA20POLY1305_SHA256_Ed25519`). Every chat is an
MLS group (two members for 1:1). On the wire, group and 1:1 application
data travel as `Payload::Mls` ciphertext. Key packages are exchanged on
connect; Welcome/commit handshake uses the same bundle. Gossip still
sees only ciphertext.

QUIC streams use a 4-byte big-endian length prefix plus the packed
envelope. Gossip carries the packed envelope as the gossip payload.

ALPN:

| ALPN            | Role                          |
|-----------------|-------------------------------|
| `glyph/dm/1`    | 1:1 signed streams            |
| `glyph/call/1`  | voice media (PCM16 16 kHz)    |
| iroh-gossip     | group rooms (topic = chat id) |
| iroh-blobs      | BLAKE3 file transfer          |

## Identity and addressing

On first launch Glyph writes `identity.key` (32-byte secret, mode 0600).
The public key is the iroh `EndpointId`. Contacts are added by exchanging
a `glyph1:` ticket: packed, signed `InviteTicket` with endpoint id, home
relay URL, and any known IP addresses.

Direct-message chat ids are deterministic:

```
blake3("glyph-dm-v1" || min(id_a, id_b) || max(id_a, id_b))
```

Group chat ids are random 32-byte values and are also iroh-gossip topic
ids.

## Delivery model

There is no store-and-forward server. If a peer is offline, the message
stays in the local outbox (`redb`) and is sent when a QUIC session is
established. Group messages reach whoever is currently in the gossip
swarm; members who join later do not automatically receive history (a
future history-sync protocol can be added on the same ALPN without
breaking clients that ignore unknown payload variants).

Relays see only QUIC ciphertext. Gossip is topic-visible at the
transport layer, but application payloads are MLS-encrypted so only
current group members can read them. Envelope signatures still bind
each datagram to an endpoint id.

## Persistence

`~/.local/share/glyph/` (or `GLYPH_DATA_DIR`):

```
identity.key      # ed25519 secret (iroh + envelope signatures)
mls/mls_signer.bin  # MLS signature key pair
glyph.redb        # contacts, chats, messages, outbox
settings.json     # appearance preferences (theme, type, surfaces)
blobs/            # iroh-blobs filesystem store
```

Override the directory with `GLYPH_DATA_DIR` to run two local instances.

## UI runtime

GPUI owns the main thread. A dedicated multi-thread Tokio runtime owns
iroh. The two sides communicate over `async-channel` / `tokio::mpsc`.
Never run iroh I/O on the GPUI executor.

## Profile, media, calls

- **Profile** is local (`redb` meta) and gossiped as a signed `Payload::Profile`
  (name, bio, status, avatar blob hash). Avatars are BLAKE3 blobs.
- **Media** is stored in iroh-blobs. A chat message carries `Attachment`
  metadata; the receiver fetches the blob from the sender's endpoint and
  caches it under `data_dir/media/<hash>`.
- **Calls** are 1:1. Invite/accept/reject/hangup travel on `glyph/dm/1`.
  After accept the caller dials `glyph/call/1` and both sides exchange
  20 ms frames of 16 kHz mono PCM16. Opus can replace the codec without
  changing signaling. Video uses the same invite (`CallMedia::audioVideo`)
  with a future second stream.

## Extending

- New message kinds: add a union variant in `schemas/glyph.capnp`
  (never reuse ordinals), map it in `glyph-protocol::Payload`, handle it
  in `glyph-core`.
- New transports: implement `iroh::protocol::ProtocolHandler` and
  `.accept(ALPN, handler)` on the router.
- Multi-device: treat additional endpoint ids as members of the same
  profile document (future); do not share `identity.key` across devices.
