# Glyph UI Architecture: Declarative MVI Navigation & FSD

This document outlines the target UI architecture for **Glyph** based on **`gpui-transit`**, **Model-View-Intent (MVI)**, and **Feature-Sliced Design (FSD)**.

---

## 1. Executive Summary & Motivation

### Current Monolithic Limitations
The legacy UI in `glyph` centers around a monolithic [`GlyphApp`](file:///c:/Users/fakelog/Projects/glyph/crates/glyph/src/app/state.rs) and a single global [`AppState`](file:///c:/Users/fakelog/Projects/glyph/crates/glyph/src/app/mvi/model.rs):
1. **Global Re-rendering («Reactivity Blast Radius»):** Any state update (e.g. typing indicators, peer status, audio telemetry) triggers `cx.notify()` on the root view, re-evaluating the entire component tree (title bar, sidebar, message scroller, composer).
2. **Shared Input & Scroller State:** There is only one global `TextareaState` (composer) and one `MessageScrollerState`. Switching chats clears messages and resets scroller offset to `0`, discarding user drafts and scroll positions.
3. **Ad-hoc Modals & Lost Focus:** Dialogs are opened via imperative closures in `window.open_dialog(...)`. Closing dialogs often drops focus into void, requiring manual mouse clicks to re-focus inputs.
4. **Fragile Navigation History:** History is tracked via a raw `Vec<ChatId>` and `navigation_index`, coupled with scattered `if state.current_page == AppPage::Settings` checks throughout `reducer.rs`.

### Architectural Goals with `gpui-transit`
- **Granular Reactivity:** Each feature manages its own `Entity<T>`, updating only its subtree on state transitions.
- **Bounded LRU Cache for Chats:** Active and recent chats preserve scroll position, drafts, and rendered message trees.
- **Hierarchical Navigation Primitives:** Declarative, type-safe stack, slot, and overlay navigators.
- **Zero-Leak Lifetimes (RAII):** Event subscriptions are bound to `NavEntry<C, V>`. Popping, dismissing, or cache eviction immediately terminates listeners.
- **Deterministic Focus Management:** Automatic focus delegation on presentation and restoration on dismissal.

---

## 2. Architectural Overview

```mermaid
flowchart TD
    subgraph CoreEngine ["1. Core Transport & Backend"]
        Core["glyph-core Session"]
        Cmds["mpsc::Sender<AppCommand>"]
        Events["async_channel::Receiver<AppEvent>"]
        Core <--> Cmds & Events
    end

    subgraph CoordinatorLevel ["2. App Coordinator (WorkspaceStore / GlyphApp)"]
        EventRouter["Core Event Router"]
        TitleBar["TitleBarFeature"]
        SlotNav["SlotNavigator<ChatRoomRoute, ChatRoomFeature> (LRU: 6)"]
        InspectorStack["StackNavigator<InspectorRoute, InspectorHost>"]
        OverlayNav["OverlayNavigator<DialogRoute, DialogHost>"]
        
        Events --> EventRouter
        EventRouter -.->|Direct Chat Events| SlotNav
        EventRouter -.->|List & Presence Events| SidebarFeature
    end

    subgraph FeatureSlices ["3. Feature Slices (MviComponent)"]
        SidebarFeature["SidebarFeature (Chats, Contacts, Search)"]
        ChatRoomFeature["ChatRoomFeature (Scroller, Composer, Audio/Video)"]
        InspectorViews["InspectorHost (Profile, GroupInfo, Media)"]
        DialogViews["DialogHost (AddContact, NewGroup, Backup)"]
    end

    SidebarFeature -->|"SidebarOutput::ChatSelected(id)"| SlotNav
    SidebarFeature -->|"SidebarOutput::OpenDialog(d)"| OverlayNav
    ChatRoomFeature -->|"ChatRoomOutput::OpenInspector(r)"| InspectorStack
    ChatRoomFeature -->|"ChatRoomOutput::SendCommand(c)"| Cmds
    InspectorViews -->|"InspectorOutput::Pop"| InspectorStack
    DialogViews -->|"DialogOutput::Dismiss"| OverlayNav
```

---

## 3. The Three Navigation Primitives in Glyph

### A. Central Conversation: `SlotNavigator`
Messenger chat rooms benefit from single-slot activation with bounded memory caching.

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ChatRoomRoute(pub ChatId);

// In Workspace Coordinator:
pub chat_slot: SlotNavigator<ChatRoomRoute, ChatRoomFeature>,
```

- **Capacity:** 6–8 active chat rooms in memory.
- **Behavior:**
  - When switching from *Chat A* to *Chat B*, *Chat A* is shelved into the LRU deque.
  - When switching back to *Chat A*, it is promoted without re-instantiating `Entity<ChatRoomFeature>`.
  - Its `TextareaState` retains unsubmitted drafts; `MessageScrollerState` retains scroll offset.
  - When cache exceeds capacity, the oldest chat entity is dropped, automatically cancelling its subscriptions.

### B. Inspector & Detail Drilling: `StackNavigator`
The right collapsible panel (3-column layout) handles user profiles, group info, and shared media drill-downs.

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum InspectorRoute {
    PeerProfile(EndpointId),
    GroupInfo(ChatId),
    SharedMedia(ChatId),
}

crate::define_route_host! {
    pub enum InspectorHost, InspectorOutput {
        PeerProfile: profile(PeerProfileFeature, ProfileOutput => InspectorOutput::Profile),
        GroupInfo: group(GroupInfoFeature, GroupInfoOutput => InspectorOutput::Group),
        SharedMedia: media(SharedMediaFeature, MediaOutput => InspectorOutput::Media),
    }
}
```

- **Stack Operations:**
  - Clicking a member inside `GroupInfo` pushes `InspectorRoute::PeerProfile(endpoint)`.
  - Header back button pops the top screen and automatically restores focus to the previous view via `pop_and_focus`.
  - Closing inspector clears the stack.

### C. Modals & Sheets: `OverlayNavigator`
Replaces all imperative `window.open_dialog` invocations.

```rust
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum DialogRoute {
    AddContact,
    NewGroup,
    UserProfile,
    Backup,
    ClearData,
    ConfirmDeleteChat { chat_id: ChatId, title: String },
}
```

- **Capabilities:**
  - Backing `saved_focus: Option<FocusHandle>`.
  - Built-in dimmed backdrop layer with outside-click dismiss.
  - Intercepts `Escape` key to dismiss top modal.
  - Guaranteed focus restoration to search bar or composer upon dismissal.

---

## 4. Feature Slices & UDF Contracts

Each feature adheres strictly to `MviComponent`:

```rust
pub trait MviComponent: Render + 'static {
    type State;
    type Intent: 'static;
    type Output: 'static;

    fn state(&self) -> &Self::State;
    fn dispatch(&mut self, intent: Self::Intent, window: &mut Window, cx: &mut Context<Self>);
}
```

### Feature Breakdown

| Feature | State Responsibility | Dispatched Intents | Emitted Outputs |
|---|---|---|---|
| **`SidebarFeature`** | Active tab (Chats/Contacts), search text, chat list, contact list, user status. | `SetTab`, `UpdateSearch`, `SelectChat`, `OpenNewChat`, `OpenSettings`. | `ChatSelected(ChatId)`, `OpenDialog(DialogRoute)`, `OpenSettings`. |
| **`ChatRoomFeature`** | `ChatRecord`, message items, scroller state, composer textarea state, recording state. | `UpdateDraft`, `SendMessage`, `LoadHistory`, `ToggleVideoCall`. | `OpenPeerInfo(EndpointId)`, `OpenGroupInfo(ChatId)`, `StartCall(CallConfig)`. |
| **`InspectorFeature`** | Loaded contact/group details, shared files list, admin action states. | `UpdateBio`, `RemoveMember`, `InspectMedia`, `Back`. | `OpenPeerProfile(EndpointId)`, `CloseInspector`. |
| **`SettingsFeature`** | Audio/video device selections, FFmpeg filter graphs, theme preferences. | `SelectAudioDevice`, `ApplyFilter`, `CheckUpdate`. | `AudioDevicesChanged`, `Close`. |

---

## 5. Event Routing Architecture

Communication between background Tokio tasks and the UI layer is mediated by the **App Coordinator**:

```mermaid
sequenceDiagram
    participant Core as glyph-core
    participant Coord as Coordinator (GlyphApp)
    participant Slot as SlotNavigator (ChatRoom)
    participant Side as SidebarFeature

    Core->>Coord: AppEvent::MessageReceived(msg)
    alt msg.chat_id == active_chat
        Coord->>Slot: ChatRoomIntent::AppendMessage(msg)
        Slot-->>Slot: Local render update (scroller)
    else msg.chat_id in LRU cache
        Coord->>Slot: ChatRoomIntent::AppendMessage(msg)
    else chat not in cache
        Coord->>Side: SidebarIntent::IncrementUnread(msg.chat_id)
    end
    Coord->>Side: SidebarIntent::UpdateLastMessage(msg)
```

> [!NOTE]
> By routing `MessageReceived` directly to the active `ChatRoomFeature`, incoming messages in the open chat do **not** cause the sidebar, window title bar, or other unrelated components to re-render.

---

## 6. Target Directory Layout

```text
crates/glyph/src/app/
├── coordinator/
│   ├── mod.rs                   # Top-level GlyphApp view & workspace layout
│   ├── event_bridge.rs          # AppEvent dispatcher into live entities
│   └── routes.rs                # RouteConfig enums (ChatRoomRoute, InspectorRoute, DialogRoute)
├── features/
│   ├── sidebar/                 # Left column: tabs, search, chat/contact lists
│   │   ├── mod.rs
│   │   ├── model.rs
│   │   └── view.rs
│   ├── chat_room/               # Center column: scroller, composer, header, call HUD
│   │   ├── mod.rs
│   │   ├── scroller.rs
│   │   └── composer.rs
│   ├── inspector/               # Right column: profile, group info, shared media
│   │   ├── mod.rs
│   │   ├── profile.rs
│   │   └── group_info.rs
│   ├── settings/                # Settings page / modal tabs
│   │   ├── mod.rs
│   │   ├── audio.rs
│   │   └── ffmpeg.rs
│   └── dialogs/                 # Modal dialog components
│       ├── mod.rs
│       ├── add_contact.rs
│       ├── backup.rs
│       └── new_group.rs
└── shared/
    ├── helpers.rs
    └── theme.rs
```

---

## 7. Migration Roadmap

The migration follows the **Strangler Fig** pattern, allowing incremental adoption without halting development:

```mermaid
flowchart LR
    P1["Phase 1: OverlayNavigator\n(Dialogs & Focus)"] --> P2["Phase 2: SlotNavigator\n(ChatRoom & Scroller)"]
    P2 --> P3["Phase 3: SidebarFeature\n(Search & List Isolation)"]
    P3 --> P4["Phase 4: StackNavigator\n(Inspector & Settings)"]
    P4 --> P5["Phase 5: Monolith Deprecation\n(Remove AppState)"]
```

### Phase 1: Modal Overlays (Lowest Risk, High Value)
- Integrate `OverlayNavigator<DialogRoute, DialogHost>` into `GlyphApp`.
- Convert `open_add_contact`, `open_new_group`, `open_backup`, `open_clear_data` to `MviComponent`.
- Eliminate `window.open_dialog` ad-hoc callbacks and fix focus drops.

### Phase 2: Chat Room Isolation
- Create `ChatRoomFeature` owning its `MessageScrollerState` and `TextareaState`.
- Initialize `SlotNavigator::new(6)` in `GlyphApp`.
- Forward `Intent::SelectChat` to `chat_slot.activate(...)`.
- Verify scroll retention and draft persistence across chat switches.

### Phase 3: Sidebar Slice
- Encapsulate search input and chat/contact filtering in `SidebarFeature`.
- Dispatch typing directly to `SidebarFeature::dispatch(SidebarIntent::UpdateSearch)`.
- Connect `SidebarOutput::ChatSelected` to `chat_slot.activate`.

### Phase 4: Inspector & 3-Column Layout
- Introduce right collapsible column with `StackNavigator<InspectorRoute, InspectorHost>`.
- Wire `ChatRoomOutput::OpenPeerProfile` and `GroupInfo` directly to inspector stack.

### Phase 5: Deprecate Legacy Monolith
- Remove `current_page`, `navigation_history`, `navigation_index`, and `messages` from `AppState`.
- Shrink `GlyphApp` into a clean coordinator view.
