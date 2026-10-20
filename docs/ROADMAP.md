# Glyph Engineering & Product Roadmap: From Native Prototype to Enterprise-Grade Secure Desktop Messenger

> **Document Status**: Production Architecture & Strategic Roadmap  
> **Authors**: Chief Product Officer (CPO) & Principal Systems Architect  
> **Target Release Line**: Glyph v0.2.0 – v2.0.0  
> **Core Technology Stack**: Rust 2024 (1.91+), `gpui` & `gpui-kit` (`gpui-component`, `gpui-base`), `gpui-transit`, `openmls` (RFC 9420), `iroh` (QUIC, Gossip, Blobs), `redb` (Embedded ACID Storage), `capnp` (Cap'n Proto serialization), `tokio` (Multi-threaded async runtime), FFmpeg / libopus (Media pipelines).

---

## Executive Overview & Architectural Thesis

Glyph was conceived as a rejection of the modern desktop messenger paradigm: resource-intensive Electron runtimes, centralized servers inspecting plaintext or metadata, opaque cloud architectures, and fragile web-based state management. 

Instead, Glyph is engineered as a **local-first, hybrid P2P/Cloud, cryptographically sovereign desktop application** written natively in Rust:
1. **GPU-Accelerated Native Interface**: Rendered via GPUI’s reactive UI tree, delivering deterministic 120 FPS frame timing and negligible memory overhead (<75 MB baseline RSS).
2. **Decentralized Cryptographic Sovereignty**: Powered by Messaging Layer Security (MLS, RFC 9420), ensuring Post-Compromise Security (PCS) and Forward Secrecy (FS) for both direct and group communications without trusting relay infrastructure.
3. **Hybrid Transport Fabric**: Combining Iroh QUIC connections for direct secret peer-to-peer tunnels, low-latency audio/video calls, and high-throughput content-addressed BLAKE3 blob transfers, backed by an untrusted cloud synchronization server (`glyph-server`) strictly for offline envelope staging.
4. **Predictable Unidirectional Data Flow (MVI)**: Strict Model-View-Intent architecture powered by hierarchical navigation primitives (`SlotNavigator`, `StackNavigator`, `OverlayNavigator`), preventing cascading re-render blast radiuses.

This roadmap outlines the **5 sequential engineering phases** required to evolve Glyph from its current foundation into a reference-grade, enterprise-ready communications platform.

```mermaid
flowchart LR
    P1["Phase 1: Foundation &\nCore UX Hardening"] --> P2["Phase 2: Advanced Messaging\n& Collaboration"]
    P2 --> P3["Phase 3: Secure Voice, Video\n& Screen Sharing"]
    P3 --> P4["Phase 4: Enterprise Security,\nMLS & Multi-Device Sync"]
    P4 --> P5["Phase 5: Extensibility,\nPlugins & Ecosystem"]
```

---

# Phase 1: Foundation & Core UX Hardening

## 1. Strategic Goals & Business Value
- **Eradicate Re-Rendering Blast Radius**: Eliminate monolithic app-level re-renders by enforcing sub-tree reactive containment through `gpui-transit` and reactive `redb` queries.
- **Guarantee 120 FPS Fluidity**: Replace naive non-virtualized collections with `uniform_list` across sidebars and message history to ensure zero frame drops under 100,000+ items.
- **Desktop Ergonomics Baseline**: Standardize on a unified design system with a 52px header baseline, platform-native window control encapsulation (macOS traffic lights vs Windows CSD/DWM), and full keyboard navigation.
- **Drastically Lower Operational Memory Footprint**: Anchor idle baseline memory below 75 MB RSS, contrasting sharply with commercial incumbents (Slack, Microsoft Teams) consuming 1.2–2.5 GB.

---

## 2. Core Epics & Feature Breakdown

### Epic 1.1: Unified Design System & Semantic Tokenization
- **Hardcoded Style Purge**: Scan and eliminate all direct color definitions (`#hex`, `rgba`) and arbitrary pixel paddings across `crates/glyph/src/app`.
- **ActiveTheme Standard**: Bind all view components directly to `cx.theme().tokens` (`ActiveTheme`). Support dynamic runtime theme changes (Light, Dark, High-Contrast OLED, Cyberpunk/Solarized) without view re-creation.
- **Header & Titlebar Baseline**:
  - Enforce a strict 52px height baseline for the application title bar, aligning breadcrumbs, search pills, call status capsules, and window controls.
  - Implement dynamic platform chrome isolation: macOS-native left-aligned traffic lights with window drag regions vs Windows 11 Fluent right-aligned Minimize/Maximize/Close buttons obeying system DPI scaling.
- **Compact Spacing & Typography Scale**: Standardize layout padding on a 4px/8px geometric grid (`gap_1`, `gap_2`, `px_3`, `py_2`), standardizing typography on tabular monospace figures for timestamps, message delivery badges, and file sizes.

### Epic 1.2: High-Performance Virtualized Lists (`uniform_list`)
- **Sidebar Chat & Contact Virtualization**:
  - Replace the current `v_flex().children(...)` loop in `SidebarFeature` with GPUI’s `uniform_list`.
  - Maintain an indexed view delegate calculating exact vertical offsets, rendering only the items visible within the viewport plus an overscan buffer of 5 items.
  - Support instant jump-to-top and keyboard cursor scrolling (`Up`/`Down` keys) without layout recalculation.
- **Bounded Chat Room Caching (`SlotNavigator`)**:
  - Solidify `SlotNavigator<ChatRoomRoute, ChatRoomFeature>` with an LRU capacity of 6 active chat rooms.
  - Preserving composer draft buffers (`TextareaState`) and message scroll offsets across chat room switches.

### Epic 1.3: Ergonomic Composer & Attachment Pipeline
- **Rich Text & CommonMark Ingestion**:
  - Enhance the composer with live syntax highlighting for code blocks, bold (`**text**`), italic (`*text*`), and inline links.
  - Auto-closing pairs for markdown syntax with smart indent preservation.
- **Secure Drag-and-Drop Attachment Staging**:
  - Support native desktop OS file drops onto the chat window with visual backdrop highlights.
  - Asynchronous staging pipeline: compute BLAKE3 hash, detect MIME types via magic byte sniffing, verify maximum file constraints, and generate 64x64 micro-thumbnails on background Tokio threads.
- **Transient Media Cache**:
  - LRU memory buffer for composer media attachments preventing repeated disk I/O when drafting messages.

### Epic 1.4: Keyboard-First Navigation & Focus Traps
- **Unified Action & Keybinding Registry**:
  - Register canonical desktop shortcuts (`Ctrl/Cmd+K` for global quick switch, `Ctrl/Cmd+N` for new chat, `Ctrl/Cmd+Shift+A` for file attachments, `Escape` for navigation back/dismissal).
- **Focus Management & Focus Traps**:
  - Wrap all modal dialogs in `OverlayNavigator` with automated `FocusHandle` containment.
  - Prevent tab traversal from escaping open dialogs into the underlying workspace.
  - Guarantee deterministic focus restoration to the previously active element upon dismissal.

---

## 3. Technical & Architectural Implementation Details

### 3.1. Virtualized Sidebar Implementation with `uniform_list`

In `crates/glyph/src/app/components/sidebar/mod.rs`, replace raw element allocation with GPUI's `uniform_list`:

```rust
// crates/glyph/src/app/components/sidebar/virtual_chat_list.rs

use gpui_kit::prelude::*;
use gpui_kit::component::uniform_list::{uniform_list, UniformListScrollHandle};
use glyph_core::ChatRecord;
use crate::app::components::sidebar::chat_item::render_chat_item;

pub struct VirtualChatList {
    scroll_handle: UniformListScrollHandle,
    item_height: Pixels,
}

impl VirtualChatList {
    pub fn new() -> Self {
        Self {
            scroll_handle: UniformListScrollHandle::new(),
            item_height: px(64.0), // Strict 64px row height for uniform calculation
        }
    }

    pub fn render(
        &self,
        chats: &[ChatRecord],
        selected_id: Option<glyph_core::ChatId>,
        cx: &mut Context<SidebarFeature>,
    ) -> impl IntoElement {
        let count = chats.len();
        let chats_ref = chats.to_vec(); // Or Arc<[ChatRecord]>
        let active = selected_id;

        uniform_list(
            cx.entity().clone(),
            "sidebar-chat-uniform-list",
            count,
            move |sidebar, visible_range, _window, cx| {
                visible_range
                    .map(|ix| {
                        let chat = &chats_ref[ix];
                        let is_selected = Some(chat.id) == active;
                        sidebar.render_chat_item(chat, is_selected, cx)
                    })
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(self.scroll_handle.clone())
        .h_full()
        .w_full()
    }
}
```

### 3.2. Title Bar Isolation & Semantic Tokens

```rust
// Standardized 52px baseline container adhering strictly to ActiveTheme
h_flex()
    .id("app-titlebar")
    .h(px(52.0))
    .w_full()
    .bg(cx.theme().tokens.sidebar)
    .border_b_1()
    .border_color(cx.theme().border)
    .items_center()
    .justify_between()
    .px_3()
    // Native window control areas
    .when(cfg!(target_os = "windows"), |el| {
        el.window_control_area(WindowControlArea::Drag)
    })
```

---

## 4. Security, Privacy & Compliance Considerations
- **Path Traversal & Symlink Attacks**: When files are dropped into the composer, canonicalize paths via `tokio::fs::canonicalize`, rejecting broken symlinks, special device nodes (`/dev/*`, `CON`, `NUL`), and unreadable file handles.
- **Secure Memory Cleaning for Inputs**: Clear sensitive text from memory buffers using the `zeroize` crate when `TextareaState` drafts are submitted or discarded.
- **Zero Raw Hex Policy**: Enforce automated CI linting (`cargo clippy` custom linter or regex scan) preventing raw CSS hex codes from entering UI modules.

---

## 5. Key Metrics & Definition of Done (DoD)
- [ ] **Frame Rate**: Minimum 120 FPS sustained scroll benchmark on displays supporting 120Hz/144Hz across a chat list with 50,000 entries (render time < 8.3ms per frame).
- [ ] **Memory**: Baseline RAM usage under 75 MB RSS with 6 cached chat rooms in `SlotNavigator`.
- [ ] **Accessibility & Keyboard**: 100% of user flows (login, add contact, create group, send message, open settings) navigable via keyboard alone without touch or mouse interaction.
- [ ] **Focus Trapping**: Modal dialogs retain focus unconditionally; pressing `Tab` cycles exclusively within the active dialog; pressing `Escape` closes the top modal and restores focus to the trigger element.

---

# Phase 2: Advanced Messaging & Collaboration

## 1. Strategic Goals & Business Value
- **De-clutter Enterprise Channels**: Provide threaded conversations and inline contextual replies to support high-density team communications.
- **Native-Speed Local Search**: Deliver sub-20ms full-text search across 500,000+ local messages without sending plaintext search queries to any cloud or relay.
- **Rich Media Immersion**: Enable fluid media viewing with local thumbnail generation, voice note waveform visualization, and progressive video scrubbing.
- **Dynamic Interaction**: Provide emoji reactions and real-time interactive polls with conflict-free optimistic updates.

---

## 2. Core Epics & Feature Breakdown

### Epic 2.1: Threaded Conversations & Nested MVI Slices
- **Message Threads & Side-Pane Inspection**:
  - Right collapsible panel (powered by `StackNavigator<InspectorRoute, InspectorHost>`) hosting `ThreadInspectionFeature`.
  - Displays root message anchor, chronological thread responses, and thread participant avatars.
- **Thread Reply Counters & Unread Synchronizer**:
  - In-line thread pills in the main chat scroller showing reply count, latest reply timestamp, and participant facepiles.
  - Fine-grained unread tracking for threads independent of main channel unread counters.

### Epic 2.2: Rich Media Engine & Voice Note Waveforms
- **Local Thumbnail & Preview Generator**:
  - Background image decoding and resizing using `image-rs` and `ffmpeg-next` worker pools.
  - Generation of compact WebP/AVIF thumbnails saved in client blob storage (`iroh-blobs`).
- **Voice Note Recording & Playback Waveforms**:
  - Real-time RMS audio level extraction during microphone capture at 50 Hz.
  - Interactive GPUI audio scrubber element displaying amplitude peaks, current playback head, and variable playback speeds (1x, 1.25x, 1.5x, 2x).

### Epic 2.3: Local Full-Text Search (FTS) & Content Indexing
- **Embedded Search Indexer**:
  - High-performance full-text search integration using SQLite FTS5 or Tantivy micro-indices embedded alongside `redb`.
  - Tokenization supporting multi-language stemming, CJK n-grams, and exact phrase matching (`"exact match"`).
- **Global Command Palette (`Ctrl/Cmd+K`)**:
  - Instant spotlight search dialog indexing contacts, chats, messages, files, and navigation actions with syntax highlighting on matched terms.

### Epic 2.4: Emoji Reactions & Interactive Polls
- **Optimistic Emoji Reactions**:
  - Quick reaction bar (`👍`, `❤️`, `🎉`, `😂`, `🔥`, `👀`) with an extensible emoji picker.
  - State deduplication: clicking an active reaction toggles it off; aggregated counts update optimistically.
- **Encrypted In-Chat Polls**:
  - Single-choice and multiple-choice polls with anonymous or public voting options.
  - Poll state aggregated via Conflict-Free Replicated Data Types (CRDT / PN-Counter) carried inside MLS application payloads.

---

## 3. Technical & Architectural Implementation Details

### 3.1. Thread State Machine & Nested MVI Slice

```rust
// crates/glyph/src/app/features/thread/model.rs

use gpui_kit::prelude::*;
use glyph_core::{ChatId, MessageId, MessageRecord};
use glyph_store::Store;
use gpui_transit::MviComponent;

#[derive(Clone, Debug)]
pub struct ThreadState {
    pub root_message: MessageRecord,
    pub replies: Vec<MessageRecord>,
    pub is_loading: bool,
}

pub enum ThreadIntent {
    LoadReplies,
    AppendReply(MessageRecord),
    PostReply { text: String },
    CloseThread,
}

pub enum ThreadOutput {
    Close,
    SendReply { root_id: MessageId, text: String },
}

pub struct ThreadFeature {
    chat_id: ChatId,
    root_id: MessageId,
    state: ThreadState,
    store: Store,
    _watcher_task: gpui::Task<()>,
}

impl MviComponent for ThreadFeature {
    type State = ThreadState;
    type Intent = ThreadIntent;
    type Output = ThreadOutput;

    fn state(&self) -> &Self::State {
        &self.state
    }

    fn dispatch(&mut self, intent: Self::Intent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            ThreadIntent::LoadReplies => {
                let replies = self.store.thread_replies(&self.chat_id, &self.root_id).unwrap_or_default();
                self.state.replies = replies;
                cx.notify();
            }
            ThreadIntent::AppendReply(msg) => {
                self.state.replies.push(msg);
                cx.notify();
            }
            ThreadIntent::PostReply { text } => {
                cx.emit(ThreadOutput::SendReply { root_id: self.root_id, text });
            }
            ThreadIntent::CloseThread => {
                cx.emit(ThreadOutput::Close);
            }
        }
    }
}
```

### 3.2. Voice Note Waveform Custom Element

```rust
// crates/glyph/src/app/components/chat/waveform.rs

use gpui_kit::prelude::*;

pub struct AudioWaveformElement {
    peaks: Vec<f32>, // Normalized 0.0 .. 1.0 amplitude levels
    playback_progress: f32, // 0.0 .. 1.0
}

impl IntoElement for AudioWaveformElement {
    type Element = Self;
    fn into_element(self) -> Self::Element { self }
}

impl Element for AudioWaveformElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("audio-waveform".into()))
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        cx: &mut Window,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = px(28.0).into();
        (cx.request_layout(style, []), ())
    }

    fn prepaint(&mut self, _id: Option<&GlobalElementId>, _bounds: Bounds<Pixels>, _request_layout: &mut Self::RequestLayoutState, _cx: &mut Window) -> Self::PrepaintState {}

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        cx: &mut Window,
    ) {
        let bar_width = 3.0;
        let gap = 2.0;
        let total_bars = (bounds.size.width.0 / (bar_width + gap)).floor() as usize;
        let displayed_peaks = self.peaks.iter().take(total_bars);

        for (i, &peak) in displayed_peaks.enumerate() {
            let x = bounds.origin.x + px(i as f32 * (bar_width + gap));
            let height = px(peak.max(0.15) * bounds.size.height.0);
            let y = bounds.origin.y + (bounds.size.height - height) / 2.0;

            let is_played = (i as f32 / total_bars as f32) <= self.playback_progress;
            let color = if is_played {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground.opacity(0.4)
            };

            cx.paint_quad(fill(
                Bounds::new(point(x, y), size(px(bar_width), height)),
                color,
            ));
        }
    }
}
```

---

## 4. Security, Privacy & Compliance Considerations
- **Search Index Encryption-at-Rest**: The local full-text search index must be encrypted using SQLCipher or encrypted block mapping using keys derived from the user's master biometric or passkey seed. Plaintext tokens must never hit the OS swap or temp directories unencrypted.
- **Audio Privacy & Anti-Spoofing**: Audio recorded for voice notes must be encoded straight into Opus bitstreams in memory, signed by the user's Ed25519 identity key, and discarded immediately from memory upon transmission.

---

## 5. Key Metrics & Definition of Done (DoD)
- [ ] **Search Latency**: p95 search query response time under 15ms across a local corpus of 500,000 messages.
- [ ] **Media Pipeline Speed**: Local thumbnail generation takes less than 25ms per image on a standard quad-core CPU; zero main-thread hitching during thumbnail batch creation.
- [ ] **Thread Reactivity**: Thread inspector opens within 1 frame (8.3ms at 120Hz) with the parent chat room's scroller retaining absolute position.

---

# Phase 3: Secure Voice, Video & Screen Sharing

## 1. Strategic Goals & Business Value
- **Zero-Trust Media Sovereign Calls**: Native desktop audio/video calls bypassing commercial SFU/MCU cloud infrastructure; direct encrypted QUIC streaming over `glyph/call/1`.
- **Low-Latency Real-Time Audio**: Deliver sub-50ms mouth-to-ear latency over LAN and sub-120ms internationally using native Opus 48 kHz encoding.
- **Native Hardware Video Acceleration**: Hardware-accelerated H.264/AV1 encoding and decoding rendered straight to GPUI canvas surfaces without intermediate CPU memory copying.
- **High-Definition Screen & Window Sharing**: Crisp 60 FPS presentation sharing with system audio loopback for engineering teams.

---

## 2. Core Epics & Feature Breakdown

### Epic 3.1: Decentralized Call State Machine
- **MVI Call Life-Cycle Core**:
  - Deterministic state machine governing call phases: `Idle`, `OutgoingRinging`, `IncomingRinging`, `Connecting`, `Connected`, `Reconnecting`, `Ended`.
  - Robust timeout handling: auto-hangup after 45s unanswered ringing; network heartbeat loss triggers progressive reconnection before graceful teardown.
- **Signaling via Authenticated DM Streams**:
  - Exchange Cap'n Proto signaling envelopes (`CallInvite`, `CallAccept`, `CallReject`, `CallHangup`, `IceCandidateEquivalent`) strictly over authenticated `glyph/dm/1` streams.

### Epic 3.2: Native Media Pipelines & Direct GPUI Rendering
- **Hardware-Accelerated Codecs**:
  - Video encoder pipeline: NVENC (NVIDIA), AMF (AMD), QuickSync (Intel), VideoToolbox (macOS), VA-API (Linux) with software AV1/H.264 fallback.
  - Video decoder pipeline: Direct DXVA2/D3D11VA (Windows), VideoToolbox (macOS), VA-API (Linux).
- **Direct GPUI Surface Presentation**:
  - Integrate decoded video frames directly into GPUI’s rendering loop via custom `gpui::Image` or hardware surface handles, eliminating RGB/YUV conversion bottlenecks on the CPU.

### Epic 3.3: Native Screen Capture & Window Picker
- **Multi-Monitor & Window Specific Capture**:
  - Windows: Modern `Graphics.Capture` (Windows 10/11 DirectX Desktop Duplication).
  - macOS: `ScreenCaptureKit` with high-DPI retina downscaling and window exclusion.
  - Linux: Wayland `xdg-desktop-portal` PipeWire stream capture.
- **Screen Picker UI Sheet**:
  - Interactive overlay modal displaying live thumbnail previews of all active desktop monitors and open application windows.

### Epic 3.4: Adaptive Bandwidth & Audio DSP
- **Dynamic Bitrate Control**:
  - Bandwidth estimator monitoring round-trip time (RTT), packet jitter, and loss percentage via QUIC telemetry.
  - Dynamically scale video resolution (from 1080p60 down to 360p15) and video bitrate (from 4.5 Mbps down to 250 kbps) in real-time.
- **Professional Audio DSP Pipeline**:
  - Integrated acoustic echo cancellation (AEC), voice activity detection (VAD), automatic gain control (AGC), and AI-based noise suppression (RNNoise / WebRTC AEC3 bindings).

---

## 3. Technical & Architectural Implementation Details

### 3.1. Robust Call State Machine in MVI

```rust
// crates/glyph/src/app/components/call/state_machine.rs

use std::time::Instant;
use glyph_core::{EndpointId, CallMedia};

#[derive(Clone, Debug, PartialEq)]
pub enum CallSessionPhase {
    Idle,
    OutgoingRinging { peer: EndpointId, started_at: Instant },
    IncomingRinging { peer: EndpointId, media: CallMedia },
    Connecting { peer: EndpointId },
    Connected {
        peer: EndpointId,
        media: CallMedia,
        connected_at: Instant,
        muted: bool,
        camera_enabled: bool,
        screen_sharing: bool,
    },
    Reconnecting { peer: EndpointId, attempt: u32, last_heartbeat: Instant },
    Ended { reason: DisconnectReason },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DisconnectReason {
    NormalHangup,
    PeerRejected,
    PeerBusy,
    TimeoutUnanswered,
    ConnectionLost,
    EncryptionError(String),
}

#[derive(Clone, Debug)]
pub enum CallSessionIntent {
    InitiateCall { peer: EndpointId, media: CallMedia },
    AcceptIncoming,
    RejectIncoming,
    ToggleMute,
    ToggleCamera,
    ToggleScreenShare,
    HeartbeatTimeout,
    Hangup,
}

pub fn reduce_call_state(
    current: &mut CallSessionPhase,
    intent: CallSessionIntent,
) -> Option<glyph_core::AppCommand> {
    match (&current, intent) {
        (CallSessionPhase::Idle, CallSessionIntent::InitiateCall { peer, media }) => {
            *current = CallSessionPhase::OutgoingRinging {
                peer,
                started_at: Instant::now(),
            };
            Some(glyph_core::AppCommand::DialCall { peer, media })
        }
        (CallSessionPhase::IncomingRinging { peer, .. }, CallSessionIntent::AcceptIncoming) => {
            let peer = *peer;
            *current = CallSessionPhase::Connecting { peer };
            Some(glyph_core::AppCommand::AcceptCall { peer })
        }
        (CallSessionPhase::IncomingRinging { peer, .. }, CallSessionIntent::RejectIncoming) => {
            let peer = *peer;
            *current = CallSessionPhase::Ended { reason: DisconnectReason::PeerRejected };
            Some(glyph_core::AppCommand::RejectCall { peer })
        }
        (CallSessionPhase::Connected { peer, muted, .. }, CallSessionIntent::ToggleMute) => {
            let new_muted = !*muted;
            *current = match current.clone() {
                CallSessionPhase::Connected { mut muted, .. } => {
                    muted = new_muted;
                    current.clone()
                }
                other => other,
            };
            Some(glyph_core::AppCommand::SetAudioMuted(new_muted))
        }
        (CallSessionPhase::Connected { peer, .. }, CallSessionIntent::Hangup) => {
            let peer = *peer;
            *current = CallSessionPhase::Ended { reason: DisconnectReason::NormalHangup };
            Some(glyph_core::AppCommand::HangupCall { peer })
        }
        _ => None,
    }
}
```

### 3.2. Jitter Buffer & Playout Engine

```rust
// crates/glyph-media/src/jitter.rs

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub struct AdaptiveJitterBuffer {
    buffer: BTreeMap<u32, (Instant, Vec<f32>)>, // Sequence number -> (Arrival, Audio Samples)
    target_delay: Duration,
    max_delay: Duration,
    last_seq: Option<u32>,
}

impl AdaptiveJitterBuffer {
    pub fn new(initial_delay: Duration) -> Self {
        Self {
            buffer: BTreeMap::new(),
            target_delay: initial_delay,
            max_delay: Duration::from_millis(200),
            last_seq: None,
        }
    }

    pub fn push(&mut self, seq: u32, samples: Vec<f32>) {
        // Discard frames older than last rendered sequence
        if let Some(last) = self.last_seq {
            if seq <= last {
                return;
            }
        }
        self.buffer.insert(seq, (Instant::now(), samples));
    }

    pub fn pop_frame(&mut self) -> Option<Vec<f32>> {
        let now = Instant::now();
        if let Some((&seq, (arrival, _))) = self.buffer.iter().next() {
            if now.duration_since(*arrival) >= self.target_delay {
                let (_, (_, samples)) = self.buffer.remove_entry(&seq).unwrap();
                self.last_seq = Some(seq);
                return Some(samples);
            }
        }
        None // Wait for jitter buffering target
    }
}
```

---

## 4. Security, Privacy & Compliance Considerations
- **E2EE Ephemeral SRTP/QUIC Keys**: Call payloads travel strictly over peer-to-peer QUIC streams negotiated with ephemeral keys authenticated via the peers' Ed25519 identity keys. Relays never possess media decryption keys.
- **Hardware Privacy Indicators**: Synchronize with system hardware status APIs to display OS-level camera/microphone indicators in the UI.
- **No Residual Media Artifacts**: Zero storage of raw audio/video frames on disk; ring buffers reside strictly in volatile memory.

---

## 5. Key Metrics & Definition of Done (DoD)
- [ ] **Mouth-to-Ear Latency**: Under 60ms on direct LAN P2P connections; under 130ms inter-region WAN.
- [ ] **Video Performance**: 1080p 60 FPS screen share streaming utilizes less than 6% CPU on modern 8-core desktop systems with hardware acceleration enabled.
- [ ] **Network Resilience**: Seamless call recovery within 1.5 seconds following network interface switches (e.g., Ethernet unplug to Wi-Fi).

---

# Phase 4: Enterprise Security, MLS & Multi-Device Sync

## 1. Strategic Goals & Business Value
- **Enterprise-Grade Cryptographic Sovereignty**: Standardize all groups on Messaging Layer Security (MLS, RFC 9420), providing scalable $O(\log N)$ group operations, continuous key rotation, and post-compromise security.
- **Multi-Device State Synchronization**: Enable users to securely register multiple desktop workstations, laptops, and mobile nodes with end-to-end encrypted synchronization without plaintext cloud escrow.
- **Verified Identities & Cryptographic Sign-Off**: Provide cryptographic fingerprint matching, QR-code cross-signing, and auditable identity verification.
- **Self-Destructing Ephemeral Messages**: Guaranteed cryptographic shredding of time-limited messages with memory-zeroization and disk overwrites.

---

## 2. Core Epics & Feature Breakdown

### Epic 4.1: Production-Grade MLS (RFC 9420) Group Protocol
- **Epoch Ratcheting & Membership Operations**:
  - Full support for MLS group evolution: `Add`, `Remove`, `Update`, `Commit`, and `Proposal` message aggregation.
  - Implement automatic Epoch ratcheting every 100 messages or every 24 hours to guarantee continuous Forward Secrecy and Post-Compromise Security.
- **KeyPackage Lifecycle Management**:
  - Automated generation, pre-buffering, and signed publication of MLS `KeyPackage` bundles to the synchronization server.
  - Depletion monitors ensuring clients always maintain a healthy buffer of unused key packages.

### Epic 4.2: Encrypted Multi-Device State Sync
- **Device Pairing via Cryptographic SAS**:
  - Pairing protocol using Short Authentication Strings (SAS) and animated visual QR codes exchanged between an authenticated primary device and a new secondary device.
  - Primary device generates an MLS `Add` proposal, adding the new device endpoint to all active group trees.
- **Direct P2P Database Delta Synchronization**:
  - Delta synchronization engine over QUIC replicating message states, contact nicknames, and user preferences between paired devices without intermediate server exposure.

### Epic 4.3: Identity Verification & Web of Trust
- **Visual Safety Numbers & Fingerprints**:
  - Cryptographic safety number generation (derived from Ed25519 public keys and MLS group tree hashes) with visual chunking (`3482-9912-4019-...`).
  - Interactive QR verification modal allowing in-person verification.
- **Identity Mutation Warnings**:
  - Immediate visual alerts when a contact’s identity key changes (e.g., new device re-registration), suspending outbound messaging until explicitly verified.

### Epic 4.4: Ephemeral Messaging & Cryptographic Shredding
- **Time-To-Live (TTL) Message Engine**:
  - Per-chat configurable burn timers (30 seconds, 5 minutes, 1 hour, 24 hours, 7 days).
  - Countdown timers rendered on message bubbles with sub-second accuracy.
- **Memory Zeroization & Secure Disk Shredding**:
  - Deep integration of `zeroize::ZeroizeOnDrop` across all decrypted memory structs.
  - Multi-pass cryptographic overwriting of `redb` disk blocks when deleting expired messages, accompanied by distributed tombstone envelopes.

---

## 3. Technical & Architectural Implementation Details

### 3.1. MLS Group Evolution Engine

```rust
// crates/glyph-crypto/src/mls/group_manager.rs

use openmls::prelude::*;
use openmls_rust_crypto::OpenMlsRustCrypto;
use glyph_protocol::{ChatId, EndpointId};
use crate::error::Result;

pub struct MlsGroupManager {
    backend: OpenMlsRustCrypto,
    group: MlsGroup,
    chat_id: ChatId,
}

impl MlsGroupManager {
    /// Add a new member to an existing enterprise group chat.
    pub fn add_member(
        &mut self,
        key_package_bytes: &[u8],
    ) -> Result<(MlsMessageOut, Welcome)> {
        let key_package = KeyPackageIn::tls_deserialize(&mut &key_package_bytes[..])?;
        let (commit, welcome, _group_info) = self.group.add_members(
            &self.backend,
            &[key_package],
        )?;

        self.group.merge_pending_commit(&self.backend)?;
        Ok((commit, welcome))
    }

    /// Automatically advance epoch for post-compromise security.
    pub fn rotate_keys(&mut self) -> Result<MlsMessageOut> {
        let (commit, _welcome, _group_info) = self.group.self_update(
            &self.backend,
            None,
        )?;
        self.group.merge_pending_commit(&self.backend)?;
        Ok(commit)
    }

    /// Encrypt an application message using current epoch keys.
    pub fn encrypt_application_message(&mut self, plaintext: &[u8]) -> Result<Vec<u8>> {
        let mls_msg = self.group.create_message(&self.backend, plaintext)?;
        let serialized = mls_msg.tls_serialize_detached()?;
        Ok(serialized)
    }
}
```

### 3.2. Secure Memory Zeroization & Tombstones

```rust
// crates/glyph-core/src/security/ephemeral.rs

use zeroize::{Zeroize, ZeroizeOnDrop};
use std::time::{Duration, Instant};

#[derive(Zeroize, ZeroizeOnDrop)]
pub struct DecryptedMessagePayload {
    pub text: String,
    pub attachment_keys: Vec<[u8; 32]>,
}

pub struct EphemeralTombstone {
    pub message_id: glyph_core::MessageId,
    pub chat_id: glyph_core::ChatId,
    pub expires_at: Instant,
}

impl EphemeralTombstone {
    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}
```

---

## 4. Security, Privacy & Compliance Considerations
- **Cryptographic Agility (Post-Quantum Ready)**: Prepare cryptographic traits for hybrid post-quantum key exchange (e.g., Kyber-768 + X25519) within the OpenMLS ciphersuite architecture.
- **Rogue Relay Protection**: The sync server operates in zero-knowledge mode: it receives only opaque MLS commit bundles and application ciphertexts, tracking strictly monotonic sequence IDs.
- **Air-Gapped & Zero-Telemetry Default**: Completely eliminate analytics beacons, crash reporting pings, or telemetry pings; privacy by architectural construction.

---

## 5. Key Metrics & Definition of Done (DoD)
- [ ] **MLS Group Operations**: Adding/removing members in a 500-user group completes in under 45ms.
- [ ] **Zero Memory Leakage**: Verified zeroization of all plaintext buffers in RAM via memory sanitizer inspection and automated core dump test suites.
- [ ] **Multi-Device Parity**: Complete message history and state synchronization between paired devices completes with zero database desynchronization across 10,000 backlogged messages.

---

# Phase 5: Extensibility, Plugins & Ecosystem

## 1. Strategic Goals & Business Value
- **Secure Ecosystem Enablement**: Open Glyph to enterprise developers, bots, and custom workflow integrations via a high-performance, sandboxed WebAssembly (Wasm) runtime.
- **Enterprise Automation & Scripting**: Provide a headless CLI and local IPC daemon allowing automated alerting, sysadmin workflows, and pipeline notifications.
- **Enterprise Distribution & Frictionless Updates**: Deliver automated CI/CD universal binary builds (Windows MSI/NSIS, macOS notarized Universal binaries, Linux Flatpak/AppImage) with cryptographically signed delta auto-updates.

---

## 2. Core Epics & Feature Breakdown

### Epic 5.1: Sandboxed WebAssembly (Wasm) Plugin Runtime
- **Wasmtime Execution Engine**:
  - Embed `wasmtime` with strict resource limiting (CPU cycle limits, 64 MB maximum memory allocation per plugin).
  - Capability-Based Security: Plugins must explicitly request permissions in a `manifest.json` (`network:read`, `messages:read`, `ui:card`).
- **Plugin Guest SDK**:
  - Provide Rust and TypeScript SDKs for building custom bots, slash commands (e.g., `/jira`, `/github`, `/poll`), and themes.

### Epic 5.2: Safe UI Extension Points & Dynamic Cards
- **Adaptive Message Card Presentation**:
  - Define declarative JSON/Cap'n Proto UI card specifications that plugins can emit to render rich interactive embeds in the message stream.
  - Sanitize all rendered HTML/Markdown elements, preventing arbitrary CSS injection or script execution.

### Epic 5.3: Headless CLI & Local IPC Daemon
- **Background Daemon Mode (`glyphd`)**:
  - Run Glyph as an un-headed headless service suitable for background servers, homelabs, or automated bot hosts.
- **Local Programmatic IPC**:
  - High-speed IPC interface over Unix Domain Sockets (Linux/macOS) and Named Pipes (Windows).
  - Type-safe JSON-RPC 2.0 / Cap'n Proto control interface enabling external scripting (e.g., `glyph-cli send --chat "DevOps" "Deployment succeeded"`).

### Epic 5.4: Universal Cross-Platform Packaging & Silent Delta Updates
- **Native Packaging Pipelines**:
  - Windows: MSI installer with automatic background servicing and NSIS standalone portable binaries.
  - macOS: Universal (Apple Silicon + Intel) DMG and PKG with automated Apple Notarization and Gatekeeper compliance.
  - Linux: Flatpak (Flathub), AppImage, and native `.deb` / `.rpm` packages with desktop environment portal integration.
- **Cryptographic Delta Updates**:
  - Client auto-updater evaluating signed release manifests, downloading binary diffs (`bsdiff`/`zstd`), and performing atomic in-place binary swapping via `self-replace`.

---

## 3. Technical & Architectural Implementation Details

### 3.1. WebAssembly Plugin Sandbox Architecture

```rust
// crates/glyph-plugin/src/sandbox.rs

use wasmtime::*;
use std::sync::Arc;
use crate::manifest::PluginManifest;

pub struct PluginHost {
    engine: Engine,
    linker: Linker<PluginContext>,
}

pub struct PluginContext {
    pub manifest: PluginManifest,
    pub fuel_remaining: u64,
}

impl PluginHost {
    pub fn new() -> Result<Self, wasmtime::Error> {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.epoch_interruption(true);

        let engine = Engine::new(&config)?;
        let mut linker = Linker::new(&engine);

        // Export safe host functions to Wasm guest
        linker.func_wrap("glyph_host", "log_info", |caller: Caller<'_, PluginContext>, ptr: i32, len: i32| {
            // Read memory safely from guest and log via tracing
        })?;

        Ok(Self { engine, linker })
    }

    pub fn load_plugin(&self, wasm_bytes: &[u8], manifest: PluginManifest) -> Result<(), wasmtime::Error> {
        let module = Module::new(&self.engine, wasm_bytes)?;
        let mut store = Store::new(&self.engine, PluginContext {
            manifest,
            fuel_remaining: 100_000_000, // Strict CPU budget
        });
        store.set_fuel(100_000_000)?;

        let instance = self.linker.instantiate(&mut store, &module)?;
        Ok(())
    }
}
```

### 3.2. Headless Daemon IPC Server

```rust
// crates/glyph-daemon/src/ipc.rs

#[cfg(unix)]
use tokio::net::UnixListener;
#[cfg(windows)]
use tokio::net::windows::named_pipe::ServerOptions;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "method", content = "params")]
pub enum IpcRequest {
    SendMessage { chat_id: String, text: String },
    GetUnreadCount,
    ListChats,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct IpcResponse {
    pub success: bool,
    pub payload: serde_json::Value,
}
```

---

## 4. Security, Privacy & Compliance Considerations
- **Total Sandbox Isolation**: WebAssembly plugins run in pure WASI sandboxes with zero ambient system authority; memory access is isolated to 32-bit linear address spaces.
- **Signed Binary Updates**: Delta updates are validated against a hardcoded Ed25519 root release key; corrupted or unsigned update payloads are automatically purged.
- **Enterprise Compliance Mode**: Ability for enterprise administrators to disable the plugin engine completely via registry keys (Windows) or configuration management policies (`/etc/glyph/policies.json`).

---

## 5. Key Metrics & Definition of Done (DoD)
- [ ] **Plugin Performance**: Wasm invocation overhead under 150 microseconds per message filter hook.
- [ ] **Daemon Resource Footprint**: Headless `glyphd` consumes less than 28 MB RSS under normal operational loads.
- [ ] **Delta Update Efficiency**: Average patch size for patch-level releases under 4.5 MB, reducing bandwidth and update latency by 90% relative to full binary downloads.

---

# Multi-Phase Master Implementation Matrix

| Phase | Milestone Name | Primary Crates Touched | Key Tech / Protocols | Primary Deliverable |
|---|---|---|---|---|
| **Phase 1** | Foundation & Core UX Hardening | `glyph`, `gpui-transit` | GPUI `uniform_list`, `ActiveTheme`, Focus Traps | 120 FPS virtualized UI, 52px header, zero blast radius |
| **Phase 2** | Advanced Messaging & Collaboration | `glyph`, `glyph-store`, `glyph-core` | Tantivy / FTS5, GPUI Waveform Element, Nested MVI | Contextual threads, sub-15ms local search, voice notes |
| **Phase 3** | Secure Voice, Video & Screen Sharing | `glyph-media`, `glyph-net`, `glyph` | NVENC/DXVA, Opus 48kHz, QUIC `glyph/call/1` | Native E2EE 1080p video calls, low-latency screen share |
| **Phase 4** | Enterprise Security & MLS | `glyph-crypto`, `glyph-protocol`, `glyph-sync` | OpenMLS (RFC 9420), SAS QR-Sync, `zeroize` | Multi-device sync, epoch rotation, self-destruct messages |
| **Phase 5** | Extensibility, Plugins & Ecosystem | `glyph-plugin`, `glyph-server`, `glyph-cli` | `wasmtime`, IPC Sockets, `self-replace` delta updates | Wasm sandbox, headless daemon, universal OS packaging |

---

# Verification, Testing & QA Strategy

Every phase of the Glyph Roadmap is backed by a continuous automated quality assurance pipeline:

```mermaid
flowchart TD
    subgraph CI ["Automated Continuous Integration Matrix"]
        Lint["Rustfmt & Clippy\n(Zero Warnings)"]
        Unit["Unit & Crypto Tests\n(OpenMLS, Envelopes)"]
        Fuzz["Fuzz Testing\n(AFL++ on Cap'n Proto codecs)"]
        UI["GPUI Headless Tests\n(TestAppContext & Navigation)"]
    end

    subgraph HardwareLab ["Physical Platform Testing"]
        Win["Windows 11 (DirectX, DWM)"]
        Mac["macOS Sonoma (Metal, Retina)"]
        Lin["Linux (Wayland & X11)"]
    end

    CI --> HardwareLab
```

1. **Deterministic Unit & State Machine Testing**: Every MVI reducer must be tested via pure headless unit tests validating 100% of state transitions (`Intent -> State + Effect`).
2. **Cryptographic Fuzz Testing**: Wire codecs and Cap'n Proto deserializers continuously fuzzed using `cargo-fuzz` (libFuzzer) to prevent memory safety issues and panic triggers.
3. **GPUI Visual & Integration Verification**: Using `gpui::TestAppContext` to execute synthetic mouse clicks, key events, and navigation assertions in a headless GPU virtual context.
4. **Network Chaos Simulation**: Simulating 15% packet loss, 250ms latency spikes, and sudden interface disconnects during active QUIC calls and MLS group operations to verify automatic reconnection and state recovery.

---

# Conclusion & Strategic Outlook

By executing this 5-phase roadmap, **Glyph** will transition from a promising native Rust prototype into a **gold-standard desktop secure communications platform**. It will demonstrate that desktop software can be hyper-fast, aesthetically refined, memory-efficient, and uncompromisingly private—setting a new benchmark for modern systems engineering and privacy-first application design.
