# Glyph Data Architecture: Local-First, Database SSOT & Reactive Queries

This document specifies the target data architecture for **Glyph**, establishing the local database (`redb`) as the **Single Source of Truth (SSOT)** with a reactive query layer for the GPUI interface and an event-driven ingestion pipeline.

---

## 1. Executive Summary & Paradigm Shift

### Current Push-Driven Architecture (Legacy)
Currently, data flows through the application via ad-hoc in-memory events (`AppEvent`):
- Network layers (QUIC sync, P2P streams) receive messages, save them into `glyph-store`, and simultaneously push `AppEvent::IncomingMessage` or `AppEvent::Chats` to the UI coordinator.
- The UI layer manually appends incoming items to in-memory `Vec<MessageRecord>` collections.
- **Pain points**:
  1. **Dual-State / Split-Brain Risk**: Discrepancies between what is rendered in RAM and what is committed to disk in `redb`.
  2. **Manual Synchronization Glue**: Handlers must remember to manually invoke helper sync routines (e.g. `emit_chats()`) after every mutation.
  3. **High Memory Overhead**: In-memory vectors duplicate database content across multiple components without unified caching or pagination.
  4. **Complex Optimistic UI**: Handling transient sending states, retries, and failures requires error-prone state management across UI layers.

### Target Architecture: Local-First + Client-side CQRS
In the new architecture:
1. **Database as Single Source of Truth**: The UI **never** reads from network streams or volatile event payloads directly. All persistent state is read strictly from `glyph-store`.
2. **Client-side CQRS**:
   - **Command / Ingestion (Write)**: API, QUIC streams, P2P packets, and user input write directly to `redb`.
   - **Query / Observation (Read)**: UI components subscribe to **Observable Queries** over `glyph-store`. When mutations commit, the store notifies observers to re-query their data slice.
3. **Optimistic Updates by Default**: User actions immediately commit local records with status flags (e.g., `MessageStatus::Pending`). Observers update the UI instantly without special-case logic.

---

## 2. State Classification: Persistent vs Ephemeral

To prevent disk I/O bottlenecks and write amplification, state is strictly partitioned:

| Category | Storage Target | Lifetime | Examples |
|---|---|---|---|
| **Persistent Domain Data** | `glyph-store` (`redb`) | Permanent (on disk) | Messages, chats, contacts, user profile, sync cursors, outbox queue, delivery statuses. |
| **Ephemeral Network Signals** | In-Memory Channels (`async_channel` / `broadcast`) | Seconds / Transient | Typing indicators (`Typing`), presence heartbeats (`PeerOnline`/`Offline`), sync progress. |
| **Streaming Media** | Raw Frame Buffers / Ring Buffers | Milliseconds | 60 FPS video frames (`VideoFrame`), 20 ms PCM audio chunks, call signaling handshakes. |
| **UI Presentation State** | GPUI Component Entity | Lifetime of View | Scroll offsets, focused input, text selection, modal backdrop state, open dropdowns. |

> [!IMPORTANT]
> Never write ephemeral signals (such as 3-second typing indicators or real-time call telemetry) to `redb`. They bypass the database and route directly through GPUI event handlers.

---

## 3. End-to-End Data Flow

```mermaid
flowchart TD
    subgraph Commands ["1. Command / Ingestion Pipeline (WRITE)"]
        UserAction["User Action (Composer / Settings)"]
        QuicPush["glyph-sync (Cloud QUIC Push)"]
        P2PStream["glyph-net (iroh P2P / Secret Stream)"]
        
        UserAction -->|AppCommand| CoreIngestion["glyph-core Ingestion Layer"]
        QuicPush -->|Envelope| CoreIngestion
        P2PStream -->|Envelope| CoreIngestion
        
        CoreIngestion -->|Atomic Write Tx| Store[("glyph-store (redb)")]
    end

    subgraph ReactiveEngine ["2. Reactive Change Bus"]
        Store -->|Post-Commit Hook| Broadcaster["StoreChangeBroadcaster (broadcast::Sender<StoreEvent>)"]
    end

    subgraph Queries ["3. Observable Queries (READ)"]
        Broadcaster -.->|"StoreEvent::MessagesChanged(chat_id)"| ChatObserver["ChatRoom Query Observer"]
        Broadcaster -.->|"StoreEvent::ChatsChanged"| SidebarObserver["Sidebar Query Observer"]
        Broadcaster -.->|"StoreEvent::ContactChanged(id)"| ContactObserver["Contact Query Observer"]

        ChatObserver -->|"Query: store.messages(chat_id, range)"| Store
        SidebarObserver -->|"Query: store.chats()"| Store
        ContactObserver -->|"Query: store.contact(id)"| Store

        ChatObserver -->|"cx.notify()"| ChatView["ChatRoomFeature (Scroller)"]
        SidebarObserver -->|"cx.notify()"| SidebarView["SidebarFeature (Chat List)"]
        ContactObserver -->|"cx.notify()"| ProfileView["ProfileFeature (Inspector)"]
    end
```

---

## 4. Lifecycles & Sequence Diagrams

### A. Outgoing Message (Optimistic UI Lifecycle)

```mermaid
sequenceDiagram
    autonumber
    participant UI as ChatRoomFeature (Composer)
    participant Core as glyph-core
    participant Store as glyph-store (redb)
    participant Bus as StoreChangeBroadcaster
    participant Net as glyph-sync / glyph-net

    UI->>Core: AppCommand::SendText { chat_id, body }
    Core->>Store: save_message(status: Pending)
    Store->>Bus: StoreEvent::MessagesChanged { chat_id }
    Bus->>UI: Notify observer
    UI->>Store: messages(chat_id, 0..50)
    UI-->>UI: Render message with 'Pending' clock icon

    par Background Transmission
        Core->>Net: Transmit packet via QUIC
        Net-->>Core: Ack / Server Timestamp
        Core->>Store: update_message_status(id, Sent)
        Store->>Bus: StoreEvent::MessagesChanged { chat_id }
        Bus->>UI: Notify observer
        UI->>Store: messages(chat_id, 0..50)
        UI-->>UI: Render message with 'Sent' checkmark icon
    end
```

### B. Incoming Remote Message Ingestion

```mermaid
sequenceDiagram
    autonumber
    participant Net as Cloud Sync / P2P Stream
    participant Core as glyph-core Ingestion
    participant Store as glyph-store (redb)
    participant Bus as StoreChangeBroadcaster
    participant Chat as Active ChatRoomFeature
    participant Side as SidebarFeature

    Net->>Core: Incoming Envelope (Cap'n Proto / MLS)
    Core->>Core: Decrypt & Validate MLS Ciphertext
    Core->>Store: save_message(status: Delivered)
    Core->>Store: update_chat_last_message(chat_id, msg)
    Store->>Bus: StoreEvent::MessagesChanged { chat_id }
    Store->>Bus: StoreEvent::ChatsChanged

    par Reactive View Updates
        Bus->>Chat: StoreEvent::MessagesChanged { chat_id }
        alt Chat is currently viewing this chat_id
            Chat->>Store: Fetch latest page
            Chat-->>Chat: Re-render scroller (cx.notify())
        end
    and
        Bus->>Side: StoreEvent::ChatsChanged
        Side->>Store: Fetch chat summaries & unread counts
        Side-->>Side: Re-render chat list snippet & badge
    end
```

---

## 5. Implementation Specification

### 5.1. Reactive Store (`glyph-store`)

`glyph-store` exposes fine-grained change events and a broadcast subscription mechanism:

```rust
// crates/glyph-store/src/events.rs

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreEvent {
    /// Messages in a specific chat have been inserted, updated, or deleted.
    MessagesChanged { chat_id: ChatId },
    /// Chat list metadata changed (last message snippet, title, pinned status, unread count).
    ChatsChanged,
    /// Contact details or profile photo updated.
    ContactChanged { endpoint_id: EndpointId },
    /// Local user profile updated.
    ProfileChanged,
    /// Outbox queue has pending messages to transmit.
    OutboxChanged,
}
```

```rust
// crates/glyph-store/src/store.rs

use tokio::sync::broadcast;
use crate::events::StoreEvent;

#[derive(Clone)]
pub struct Store {
    db: std::sync::Arc<redb::Database>,
    change_tx: broadcast::Sender<StoreEvent>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = redb::Database::create(path)?;
        let (change_tx, _) = broadcast::channel(512);
        let store = Self {
            db: std::sync::Arc::new(db),
            change_tx,
        };
        store.init()?;
        Ok(store)
    }

    /// Subscribe to reactive store mutations.
    pub fn subscribe(&self) -> broadcast::Receiver<StoreEvent> {
        self.change_tx.subscribe()
    }

    /// Internal helper: emits event only after write transaction successfully commits.
    fn notify(&self, event: StoreEvent) {
        let _ = self.change_tx.send(event);
    }

    pub fn save_message(&self, msg: &MessageRecord) -> Result<()> {
        let tx = self.db.begin_write()?;
        {
            // ... write message and secondary indices ...
        }
        tx.commit()?;
        
        self.notify(StoreEvent::MessagesChanged { chat_id: msg.chat_id });
        self.notify(StoreEvent::ChatsChanged);
        Ok(())
    }
}
```

### 5.2. Query Observation in GPUI (`glyph`)

Components in GPUI leverage `cx.spawn(...)` to establish RAII-scoped background listeners that re-query the database whenever relevant events fire:

```rust
// crates/glyph/src/app/features/chat_room/model.rs

pub struct ChatRoomFeature {
    chat_id: ChatId,
    store: Store,
    messages: Vec<MessageRecord>,
    _watcher_task: gpui::Task<()>,
}

impl ChatRoomFeature {
    pub fn new(chat_id: ChatId, store: Store, cx: &mut Context<Self>) -> Self {
        let initial_messages = store.messages(&chat_id, 0, 50).unwrap_or_default();
        let target_chat_id = chat_id;
        let query_store = store.clone();
        let mut subscriber = store.subscribe();

        // Spawn observer task bounded to this Entity's lifetime
        let watcher_task = cx.spawn(|this, mut cx| async move {
            while let Ok(event) = subscriber.recv().await {
                if let StoreEvent::MessagesChanged { chat_id } = event {
                    if chat_id == target_chat_id {
                        // Re-query database from disk
                        let fresh_messages = query_store.messages(&target_chat_id, 0, 50).unwrap_or_default();
                        
                        // Mutate view state on GPUI main thread
                        let update_result = this.update(&mut cx, |view, cx| {
                            view.messages = fresh_messages;
                            cx.notify();
                        });

                        if update_result.is_err() {
                            break; // View dropped; unsubscribe
                        }
                    }
                }
            }
        });

        Self {
            chat_id,
            store,
            messages: initial_messages,
            _watcher_task: watcher_task,
        }
    }
}
```

### 5.3. Ingestion Worker in `glyph-core`

The core session loop becomes purely ingestion-oriented:

```rust
// crates/glyph-core/src/session.rs

async fn handle_network_envelope(store: &Store, envelope: DecryptedEnvelope) -> Result<()> {
    match envelope.payload {
        Payload::Chat(msg) => {
            let record = MessageRecord::from_network(msg);
            // Single point of persistence:
            store.save_message(&record)?;
            // No manual `emit_chats()` or `app_tx.send(AppEvent::IncomingMessage)` needed!
            // `store.save_message` automatically triggers observers.
        }
        Payload::DeliveryReceipt { message_id, status } => {
            store.update_message_status(&message_id, status)?;
        }
        // ...
    }
    Ok(())
}
```

---

## 6. High-Throughput Sync & Debouncing

When retrieving large backlogs (e.g., initial sync or reconnection after being offline):
1. **Batch Transactions**: `glyph-sync` inserts envelopes within a single `begin_write()` transaction containing up to 100 items.
2. **Debounced Notification**: Observers receive a single aggregated `StoreEvent::MessagesChanged` event per transaction commit, rather than 100 discrete notifications.
3. **Bounded Broadcast Channel**: A ring buffer channel (`capacity = 512`) prevents memory bloat. If a slow view lags behind, it can catch up with a full query upon receiving `broadcast::error::RecvError::Lagged`.

---

## 7. Migration Roadmap

1. **Phase 1: `glyph-store` Event Broadcaster**
   - Add `StoreEvent` enum in `crates/glyph-store/src/events.rs`.
   - Add `change_tx: broadcast::Sender<StoreEvent>` inside `Store`.
   - Fire events inside write transactions (`save_message`, `upsert_contact`, `set_profile`, `delete_chat`).

2. **Phase 2: Reactive Ingestion in `glyph-core`**
   - Make `glyph-core` treat `Store` as write-first for incoming P2P and sync envelopes.
   - Deprecate manual propagation of `AppEvent::IncomingMessage`, `AppEvent::Chats`, and `AppEvent::Messages` for view updates.
   - Retain ephemeral `AppEvent` variants only for transient signals (`Typing`, `Call`, `VideoFrame`).

3. **Phase 3: GPUI View Subscriptions**
   - Refactor `SidebarFeature` to observe `StoreEvent::ChatsChanged` and read `store.chats()`.
   - Refactor `ChatRoomFeature` to observe `StoreEvent::MessagesChanged { chat_id }` and read `store.messages(chat_id, ...)`.
   - Connect message status checkmarks directly to `MessageRecord.status` in the database.
