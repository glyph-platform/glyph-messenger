# Glyph — Agent Guidelines & Architecture Rules

This document provides normative instructions and system guidelines for AI coding agents working on the **Glyph** repository.

---

## 1. Project Overview & Tech Stack

Glyph is a high-performance native desktop messenger built with a hybrid delivery architecture:
- **Cloud Sync (`glyph/sync/1`)**: Offline-first delivery, MLS (RFC 9420) end-to-end encryption, push subscriptions via `glyph-server`.
- **P2P Secret Mode (`glyph/secret/1`, `glyph/dm/1`, `glyph/call/1`)**: Direct peer-to-peer communication over [iroh](https://iroh.computer) QUIC connections without intermediary servers, 16 kHz PCM audio and up to 1080p video calls.
- **Local Storage (SSOT)**: Embedded key-value database [redb](https://github.com/cberner/redb) as Single Source of Truth (`glyph-store`).

### Core Technology Stack:
- **Language**: Rust 2024 edition (1.91+).
- **UI Framework**: **`lawn-ui`** (shadcn/ui-inspired component system for GPUI on top of `gpui-base` and `gpui-fast`).
- **UI Navigation & MVI**: **`gpui-transit`** (declarative slot, stack, and overlay navigators).
- **Network / Crypto**: `iroh`, `openmls`, `capnp` (Cap'n Proto protocol schemas).

---

## 2. UI Development with `lawn-ui`

> [!IMPORTANT]
> **We have migrated completely to `lawn-ui`.**
> Never use legacy `glyph-ui` or standalone `gpui-kit`. Always import from `lawn-ui`.

### A. Core Imports and Re-exports
`lawn-ui` re-exports GPUI primitives, base behavior, and icon assets:
```rust
use gpui::*; // or lawn_ui::gpui::*
use lawn_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};
use lawn_ui::button::Button;
use lawn_ui::dialog::{Dialog, DialogTitle, DialogDescription, DialogFooter, DialogHeader};
use lawn_ui::forms::{Input, InputState, Select, SelectItem, NumberInput, Combobox};
use lawn_ui::switch::Switch;
use lawn_ui::checkbox::Checkbox;
use lawn_ui::card::Card;
use lawn_ui::badge::Badge;
use lawn_ui::avatar::Avatar;
use lawn_ui::tooltip::Tooltip;
use lawn_ui::IconName;
```

### B. Standard Component Catalog
- **Buttons**: `lawn_ui::Button` — variants: `.primary()`, `.secondary()`, `.outline()`, `.ghost()`, `.destructive()`, `.link()`. Sizes: `.small()` (28px), `.medium()` (36px, default), `.large()` (40px).
- **Forms & Inputs**:
  - `Input` & `InputState`: text, password, clearable, prefix/suffix icons.
  - `Select` & `SelectItem`: dropdown popover selectors.
  - `NumberInput`: numeric stepper with bounds and steps.
  - `Switch`: toggle switch with spring animation.
  - `Checkbox`: checked, unchecked, indeterminate.
  - `Field`: labeled form field with error text container.
- **Settings System**:
  - `lawn_ui::setting::{SettingPage, SettingGroup, SettingItem, SettingField}`
  - Standardized search, group headers, and responsive two-column/single-column layout.
- **Overlays**:
  - Modals: `window.open_dialog(...)` or `DialogHost` via `gpui-transit`.
  - Drawers: `lawn_ui::Sheet`.
  - Toasts: `window.push_toast(...)`.
  - Escape handling: always wire `Cancel` action to dismiss overlays and restore focus.
- **Chat Primitives** (feature `chat`):
  - `Bubble`, `Message`, `MessageScroller`, `Attachment`.

### C. Theming & Design System (FigCraft Luma Neutral)
- **Zero raw colors**: Never hardcode hex codes or RGB literals.
- **Semantic tokens**: Access tokens through `cx.theme()` (enabled by `ActiveTheme` trait):
  - Surfaces: `cx.theme().background`, `cx.theme().card`, `cx.theme().popover`.
  - Content: `cx.theme().foreground`, `cx.theme().muted_foreground`.
  - Accents: `cx.theme().primary`, `cx.theme().secondary`, `cx.theme().accent`.
  - Borders & Rings: `cx.theme().border`, `cx.theme().ring`.
- **Theme Modes**: Supports both Light and Dark themes, compliant with WCAG 2.1 AA contrast standards.

---

## 3. UI Architecture & Navigation

The UI follows **Feature-Sliced Design (FSD)** and **Model-View-Intent (MVI)** patterns:

### Directory Structure (`crates/glyph/src/app/`):
- **`shell/`**:
  - `navigation_rail.rs`: Left navigation rail (54 px) with main section icons.
  - `title_bar/`: Platform title bar (40 px) with status capsules, sync badge, and window controls.
  - `layout/main_layout.rs`: Resizable 3-pane layout (`ResizablePanelGroup`).
- **`features/`**:
  - `chat_list/`: Dialog list, contacts list, search filter.
  - `chat_room/`: Central conversation view, composer, message history.
  - `calls/`: Audio/video call HUD, grid, and `SharedMediaPlayer`.
  - `inspector/`: Right details pane (peer profile, group info, media gallery).
  - `settings/`: 6-section settings workstation (Appearance, Audio/Video, Network, Data, Updates).
  - `network/`: Topology viewer and relay monitors.
  - `vault/`: Media and attachments repository.
- **`dialogs/`**:
  - `DialogHost`: add contact, new group, profile, clear data, backup modals.
- **`mvi/`**:
  - `store.rs`: Central MVI state store holding navigators and shared state.

### Navigation Primitives (`gpui-transit`):
1. **Central panel**: `SlotNavigator<ChatRoomRoute, ChatRoomFeature>` (LRU-cached active chats, preserving scroll and drafts).
2. **Right inspector**: `StackNavigator<InspectorRoute, InspectorHost>` (contextual inspector stack with `pop_and_focus`).
3. **Modal overlays**: `OverlayNavigator<DialogRoute, DialogHost>` (focused modal dialogs with Escape cascade).

### State Management:
- Avoid the "God Object" anti-pattern in `state.rs`. Feature actions and business logic belong in feature-specific `app_ext.rs` files.
- Access application state through explicit getters (`app.state()`).

---

## 4. Normative Rules for Coding Agents

1. **Never invent APIs**:
   Always verify the actual method signatures in `lawn-ui` or in the existing Glyph codebase before writing code. Guessing web-like APIs is the #1 cause of build breaks.
2. **Reuse `lawn-ui` components**:
   Do not write custom `div().flex()` buttons, switches, or text fields when `lawn_ui` already provides accessible, styled components.
3. **Preserve Focus & Accessibility**:
   - Modals must trap focus while open.
   - Pressing `Escape` must dismiss the topmost overlay and return focus to its trigger.
   - Interactive elements must be navigable via keyboard (`Tab`, `Shift-Tab`, `Enter`, `Space`).
4. **Draft & Input Safety**:
   - Never clear user input fields in `composer` or `forms` until `CommandAccepted` or explicit user confirmation.
   - Failed message transmissions must preserve input for retry.
5. **Stable Identity**:
   - Repeated elements must have domain-derived IDs (`ElementId`), never raw numeric loop indices.

---

## 5. Verification Commands

Before concluding any UI or feature modification, always verify your changes:

- **Check syntax & types**:
  ```bash
  cargo check -p glyph-messenger
  ```
- **Run tests (offline / locked)**:
  ```bash
  cargo test -p glyph-messenger --offline --locked -- --skip updater::tests::test_live_github_api_check
  ```
- **Format code**:
  ```bash
  cargo fmt --all --check
  ```

---

## 6. Agent Skills Reference

For in-depth guides and API references, consult the workspace skills:
- **`lawn-ui`** (`.agents/skills/lawn-ui/SKILL.md`): Component catalog, setup, recipes, GPUI mechanics (events, focus, async, testing).
- **`lawn-ui-design-guides`** (`.agents/skills/lawn-ui-design-guides/SKILL.md`): Visual hierarchy, spacing, density, copy guidelines, accessibility checklist.

---

## 7. Closing GitHub Tasks

Completing a GitHub task includes creating a local commit for the verified task changes, closing the issue, and updating its project card. Closing the issue alone does not complete the workflow. Explicit user instructions take precedence, including requests not to commit.

1. Confirm that the implementation and required checks are complete. Report any unrelated failures or environment limitations; do not mark unfinished work as completed.
2. Before closing the task, create a local commit containing only its changes. Review the diff and existing staged changes first; isolate the task changes without committing, discarding, or unstaging unrelated work. Do not use blanket staging or `git commit -a` in a dirty workspace. If task changes share files with unrelated edits, select only the relevant hunks or use an isolated index. Include the issue number in the commit message and report the resulting commit hash.
3. When the user authorizes closing the task, close the issue with reason `completed`:
   ```bash
   gh issue close <issue-number> --repo glyph-platform/glyph-messenger --reason completed
   ```
4. Update the matching issue card in **Glyph roadmap**: https://github.com/orgs/glyph-platform/projects/3/ to **Done**. Identify the card by its exact issue URL, not by title or list position.
5. Discover the current project ID, Status field ID, Done option ID, and item ID before updating. Do not hardcode GraphQL IDs:
   ```bash
   gh project view 3 --owner glyph-platform --format json
   gh project field-list 3 --owner glyph-platform --format json
   gh project item-list 3 --owner glyph-platform --format json --limit 100 --jq '.items[] | select(.content.url == "https://github.com/glyph-platform/glyph-messenger/issues/<issue-number>") | {id, status, title}'
   gh project item-edit --id <item-id> --project-id <project-id> --field-id <status-field-id> --single-select-option-id <done-option-id>
   ```
   Ensure the issue is included in the returned items; paginate or increase the limit if necessary. If the card is missing or permissions prevent an update, report that explicitly instead of claiming the project status changed.
6. Read back both the issue state and the project card status. Confirm **CLOSED / COMPLETED** and **Done** before reporting success. If only one update succeeds, state which part remains incomplete.
7. Local commits are part of task completion unless the user explicitly says otherwise. Pushes, PR publication, and messages/comments require separate authorization. Preserve existing local changes and follow the user's publication instructions.
