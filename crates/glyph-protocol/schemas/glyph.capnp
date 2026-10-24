@0xbf08e3c91a7d4621;

# Glyph wire protocol.
#
# Every datagram on the QUIC stream (and every gossip payload) is a packed
# Cap'n Proto `Envelope`. The nested `payload` field is itself a packed
# Cap'n Proto `Payload` message. Envelopes are signed over a canonical
# concatenation of the header fields plus the payload bytes.

const protocolVersion :UInt16 = 1;

struct Envelope {
  version @0 :UInt16;
  timestampMs @1 :UInt64;
  nonce @2 :Data;       # 16 bytes, unique per send (gossip de-dup + replay)
  sender @3 :Data;      # 32-byte endpoint id / ed25519 public key
  signature @4 :Data;   # 64-byte ed25519 signature
  payload @5 :Data;     # packed Cap'n Proto Payload
}

struct Payload {
  union {
    handshake @0 :Handshake;
    handshakeAck @1 :HandshakeAck;
    chat @2 :ChatMessage;
    ack @3 :Ack;
    presence @4 :Presence;
    typing @5 :Typing;
    receipt @6 :Receipt;
    invite @7 :Invite;
    profile @8 :Profile;
    fileOffer @9 :FileOffer;
    ping @10 :Ping;
    pong @11 :Pong;
    callInvite @12 :CallInvite;
    callAccept @13 :CallAccept;
    callReject @14 :CallReject;
    callHangup @15 :CallHangup;
    mlsKeyPackage @16 :MlsKeyPackage;
    mls @17 :MlsBundle;
    syncRequest @18 :SyncRequest;
    syncResponse @19 :SyncResponse;
    keyUpload @20 :KeyPackageUpload;
    keyQuery @21 :KeyPackageQuery;
    keyResponse @22 :KeyPackageResponse;
    serverEnvelope @23 :ServerEnvelope;
    serverEnvelopeAck @24 :ServerEnvelopeAck;
    blobUpload @25 :BlobUpload;
    blobUploadAck @26 :Data;
    blobQuery @27 :BlobQuery;
    blobResponse @28 :BlobResponse;
    callMediaSync @29 :CallMediaSync;
    sharedMediaInvite @30 :SharedMediaInvite;
    sharedMediaInviteResponse @31 :SharedMediaInviteResponse;
    sharedMediaEnd @32 :SharedMediaEnd;
  }
}

struct Handshake {
  displayName @0 :Text;
  protocolVersion @1 :UInt16;
  avatarHash @2 :Data;
}

struct HandshakeAck {
  displayName @0 :Text;
  protocolVersion @1 :UInt16;
  accepted @2 :Bool;
}

struct ChatMessage {
  chatId @0 :Data;        # 32 bytes
  messageId @1 :Data;     # 16-byte UUID
  body @2 :Text;
  replyTo @3 :Data;       # 16-byte UUID, empty if none
  attachments @4 :List(Attachment);
}

struct Attachment {
  blobHash @0 :Data;      # 32-byte BLAKE3
  name @1 :Text;
  mime @2 :Text;
  size @3 :UInt64;
}

struct Ack {
  messageId @0 :Data;
}

enum PresenceStatus {
  online @0;
  away @1;
  offline @2;
  busy @3;
}

struct Presence {
  status @0 :PresenceStatus;
  chatId @1 :Data;
}

struct Typing {
  chatId @0 :Data;
  isTyping @1 :Bool;
}

enum ReceiptKind {
  delivered @0;
  read @1;
}

struct Receipt {
  messageId @0 :Data;
  kind @1 :ReceiptKind;
}

struct Invite {
  chatId @0 :Data;
  title @1 :Text;
  bootstrap @2 :List(Data);  # 32-byte endpoint ids
}

struct Profile {
  displayName @0 :Text;
  avatarHash @1 :Data;
  bio @2 :Text;
  status @3 :Text;
}

struct FileOffer {
  chatId @0 :Data;
  attachment @1 :Attachment;
}

struct Ping {
  seq @0 :UInt64;
}

struct Pong {
  seq @0 :UInt64;
}

enum CallMedia {
  audio @0;
  audioVideo @1;
}

struct CallInvite {
  callId @0 :Data;
  chatId @1 :Data;
  media @2 :CallMedia;
}

struct CallAccept {
  callId @0 :Data;
}

struct CallReject {
  callId @0 :Data;
  reason @1 :Text;
}

struct CallHangup {
  callId @0 :Data;
}

enum CallMediaAction {
  load @0;
  play @1;
  pause @2;
  seek @3;
  stop @4;
}

struct CallMediaSync {
  callId @0 :Data;
  blobHash @1 :Data;
  name @2 :Text;
  action @3 :CallMediaAction;
  positionMs @4 :UInt64;
  startsAtMs @5 :UInt64;
  playlist @6 :List(SharedMediaTrack);
  playlistIndex @7 :UInt32;
}

struct SharedMediaTrack {
  blobHash @0 :Data;
  name @1 :Text;
}

struct SharedMediaInvite {
  sessionId @0 :Data;
  chatId @1 :Data;
  playlist @2 :List(SharedMediaTrack);
  playlistIndex @3 :UInt32;
}

struct SharedMediaInviteResponse {
  sessionId @0 :Data;
  accepted @1 :Bool;
}

struct SharedMediaEnd {
  sessionId @0 :Data;
}

# Fresh MLS KeyPackage (RFC 9420). Sent on connect so peers can add us.
struct MlsKeyPackage {
  package @0 :Data;
}

# Encrypted MLS handshake or application ciphertext for a chat.
# `wire` is a TLS-serialized MlsMessage. `ratchetTree` is set on Welcome.
struct MlsBundle {
  chatId @0 :Data;
  wire @1 :Data;
  ratchetTree @2 :Data;
}

# Shareable invite used out-of-band (clipboard / QR). Signed by the issuer.
struct InviteTicket {
  version @0 :UInt16;
  endpointId @1 :Data;
  relayUrl @2 :Text;
  addrs @3 :List(Text);     # socket addrs as "ip:port"
  displayName @4 :Text;
  issuedMs @5 :UInt64;
  signature @6 :Data;
}

enum ChatType {
  cloudDirect @0;
  cloudGroup @1;
  p2pSecret @2;
}

struct ChatCursor {
  chatId @0 :Data;
  lastSeqId @1 :UInt64;
}

struct ServerEnvelope {
  seqId @0 :UInt64;
  chatId @1 :Data;
  sender @2 :Data;
  timestampMs @3 :UInt64;
  ciphertext @4 :Data;
}

struct SyncRequest {
  deviceId @0 :Data;
  cursors @1 :List(ChatCursor);
  limit @2 :UInt32;
}

struct SyncResponse {
  envelopes @0 :List(ServerEnvelope);
  hasMore @1 :Bool;
}

struct KeyPackageUpload {
  endpointId @0 :Data;
  keyPackages @1 :List(Data);
}

struct KeyPackageQuery {
  endpointId @0 :Data;
}

struct KeyPackageResponse {
  endpointId @0 :Data;
  keyPackage @1 :Data;
}

struct ServerEnvelopeAck {
  chatId @0 :Data;
  seqId @1 :UInt64;
}

struct BlobUpload {
  hash @0 :Data;
  data @1 :Data;
}

struct BlobQuery {
  hash @0 :Data;
}

struct BlobResponse {
  hash @0 :Data;
  data @1 :Data;
}

