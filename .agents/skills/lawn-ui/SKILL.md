---
name: lawn-ui
description: 'How to build desktop applications with lawn-ui, the Rust UI framework and design system for GPUI (on top of gpui-base and gpui-fast). Use when writing or modifying UI components (Button, Input, Select, Dialog, Sheet, Tabs, Sidebar, Table, Card, Settings, Switch, Checkbox, Chat, etc.), managing component state, theming with FigCraft Luma tokens, handling window overlays, and applying GPUI mechanics: actions, keybindings, async tasks, contexts, custom elements, entities, events, focus, layout, and headless UI integration tests. Holds the normative Coding Guides. Pairs with the lawn-ui-design-guides skill for design standards.'
---

# lawn-ui

Applications depend on `lawn-ui` (with `gpui-fast` and `gpui-transit` where navigation is needed).
GPUI types and base primitives are re-exported:
- `lawn_ui::gpui` (or `gpui` crate)
- `lawn_ui::base` (unstyled behavior from `gpui-base`)
- `lawn_ui::assets` (embedded Lucide icons via `lawn-ui-assets`)
- `lawn_ui::application` (platform application runner)
- `lawn_ui::Root` (root view container required for dialogs, sheets, tooltips, toasts)
- `lawn_ui::TitleBar` (custom platform title bar)

Start with [component-family conventions](references/conventions.md) to choose the constructor, state owner, event, and layout contract for the task.

For a complete compiled view with retained state, subscriptions, and overlay layers, read [the tested application recipe](references/recipes.md).

## Read the Guides First

Two guides hold the rules this skill assumes. They are requirements, not inspiration.

| Guide | Read before |
| --- | --- |
| Design Guides, skill `lawn-ui-design-guides` | Choosing components, layout, spacing, hierarchy, color, density, interaction states, overlays, motion, interface copy |
| [Coding Guides](references/coding-guides.md) | Crate layering, `RenderOnce` vs `Entity<T>`, state ownership, `ElementId`, events, focus, async, public API, naming, testing |

Read the Design Guides first when the change has a visible surface.

### Coding Guides section map

Read the whole guide for a new crate, module, or feature. For a narrow change, read "Architecture at a glance" and "Rules for coding agents" first, then the section for the change (`grep -n '^## ' references/coding-guides.md`).

| Section | Read when |
| --- | --- |
| Architecture at a glance | Always; crate layering, ownership boundary |
| Bootstrap and root ownership | `main`, `init`, `Root`, window creation, app-level state |
| Understand GPUI's phases and contexts | Anything touching `App`, `Window`, `Context<T>`, render vs update |
| Choose the right unit | Deciding `RenderOnce` vs `Entity<T>` vs custom `Element` |
| State ownership | Where a piece of state lives, who mutates it, `Entity<State>` handles |
| Stable identity | `ElementId`, lists, repeated elements, keyed state |
| Rendering and composition | `render`, builder chains, `when`/`map`, child composition |
| Behavior and presentation boundary | `gpui-base` vs `lawn-ui` vs application code |
| Theme and styling | `cx.theme()`, tokens, `StyledExt`, sizes, variants |
| Events, actions, and focus | `cx.emit`, `subscribe`, `actions!`, keybindings, `FocusHandle` |
| Async work and side effects | `cx.spawn`, `background_spawn`, `Task`, I/O, timers |
| Layout, measurement, and scrolling | Flex layout, sizing, `overflow`, scroll handles, measuring |
| Lists, tables, and large data | `VirtualList`, `List`, `Table`, delegates, large collections |
| Settings layout system | `SettingPage`, `SettingGroup`, `SettingItem`, `SettingField` |
| Public API design | Anything `pub`: builders, private fields, setter and reader naming |
| Platform and capability boundaries | macOS/Windows/Linux differences, feature gates |
| File and naming conventions | New files, modules, type and method names, `Kind` suffix, `Context` |
| Testing strategy | What to test, `#[gpui::test]` or UI integration tests with `gpui-base` |

### Non-negotiables

- **Never invent an API.** Check `lawn-ui` source and existing Glyph modules for real signatures. Do not translate from web or older libraries by guessing.
- **Use `lawn-ui` first.** Do not create ad-hoc styled divs when standard `lawn_ui` components (`Button`, `Input`, `Select`, `Switch`, `Card`, `Badge`, `Dialog`, etc.) already implement accessibility, theme tokens, and interaction states.
- **Framework owns behavior, application owns presentation.** Do not embed raw hex or RGB colors; use `cx.theme()` tokens.
- **Stable identity.** Repeated elements require domain-derived `ElementId`s (e.g. `ElementId::Name(format!("chat-{}", id).into())`), never list indexes.
- **Escape closes overlays.** Overlays (dialogs, sheets, menus) must support `Escape` to close and return focus.
- **Spell `Context` out.** GPUI's context is `cx`. Feature or domain contexts must be named explicitly after what they hold.

## Quick Reference

Setup and examples: [references/usage.md](references/usage.md).

```rust
use gpui::*;
use lawn_ui::{ActiveTheme, StyledExt, WindowExt, h_flex, v_flex};
use lawn_ui::button::Button;

// Initialization in main:
lawn_ui::application()
    .with_assets(GlyphAssets)
    .run(|cx| {
        lawn_ui::init(cx); // MUST be first before opening windows
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| MyView::new(window, cx));
            cx.new(|cx| lawn_ui::Root::new(view, window, cx))
        })
        .expect("failed to open window");
    });
```

- **Stateless** (`RenderOnce`): build in `render`:
  `Button::new("save").primary().label("Save").on_click(|_, _, _| {})`
- **Stateful**: hold `Entity<State>` in the view, pass a reference in `render`:
  `let input = cx.new(|cx| InputState::new(window, cx));` then `Input::new(&self.input)`
- **Sizes**: `.small()` (28px), `.medium()` (36px, default), `.large()` (40px)
- **Theme**: `cx.theme().primary`, `.background`, `.foreground`, `.border`, `.muted`, `.accent`
- **Overlays**: `window.open_dialog(...)`, `window.open_sheet(...)`, `window.push_toast(...)` via `lawn_ui::WindowExt`

## Component Catalog

Standard import paths in `lawn-ui`:

### Input & Form

| Component | Import | Notes |
| --- | --- | --- |
| `Input` | `lawn_ui::forms::{Input, InputState}` or `lawn_ui::input::{Input, InputState}` | Stateful. Text, password, clearable, icons |
| `Textarea` | `lawn_ui::forms::{Textarea, TextareaState}` or `lawn_ui::input::{Textarea, TextareaState}` | Stateful. Multi-line editor |
| `NumberInput` | `lawn_ui::forms::NumberInput` | Stepper with decrement/increment controls, bounds |
| `OtpInput` | `lawn_ui::forms::OtpInput` | Segmented passcode input boxes |
| `Select` | `lawn_ui::forms::{Select, SelectItem}` or `lawn_ui::select::{Select, SelectItem}` | Popover dropdown selector with items list |
| `Combobox` | `lawn_ui::forms::{Combobox, ComboboxItem}` | Searchable autocomplete select |
| `DatePicker` | `lawn_ui::forms::DatePicker` | Date input trigger with calendar popover |
| `Checkbox` | `lawn_ui::checkbox::Checkbox` | Checked, unchecked, indeterminate |
| `Switch` | `lawn_ui::switch::Switch` | Animated toggle switch with focus rings |
| `Radio` | `lawn_ui::radio::{Radio, RadioGroup}` | Single selection radio groups |
| `Slider` | `lawn_ui::slider::Slider` | Range/value sliders with drag support |
| `Toggle` | `lawn_ui::toggle::{Toggle, ToggleGroup}` | Pressed/unpressed button states |
| `Calendar` | `lawn_ui::calendar::Calendar` | Monthly grid calendar view |
| `Field` | `lawn_ui::form::Field` | Form field layout with label and error message |

### Display & Feedback

| Component | Import | Notes |
| --- | --- | --- |
| `Button` | `lawn_ui::button::Button` | 6 variants: `Primary`, `Secondary`, `Outline`, `Ghost`, `Destructive`, `Link` |
| `Icon` | `lawn_ui::{Icon, IconName}` | Lucide icons embedded via `lawn-ui-assets` |
| `Badge` | `lawn_ui::badge::Badge` | Semantic status badges and counters |
| `Avatar` | `lawn_ui::avatar::Avatar` | Image avatar, initials fallback, status dot |
| `Card` | `lawn_ui::card::{Card, CardHeader, CardTitle, CardContent, CardFooter}` | Container card with structured sections |
| `Alert` | `lawn_ui::alert::Alert` | Banners: `Default`, `Info`, `Success`, `Warning`, `Destructive` |
| `Progress` | `lawn_ui::primitives::progress::Progress` | Determinate progress bars |
| `Skeleton` | `lawn_ui::skeleton::Skeleton` | Loading shimmer placeholders |
| `Item` | `lawn_ui::item::Item` | Structured list item with icon, title, description |
| `Empty` | `lawn_ui::empty::{Empty, EmptyIcon, EmptyTitle, EmptyDescription}` | Empty state placeholder with CTA |
| `Tooltip` | `lawn_ui::tooltip::Tooltip` | Hover tooltip with anchor positioning |
| `Separator` | `lawn_ui::separator::Separator` | Horizontal and vertical dividers |

### Overlay & Popups

| Component | Import | Notes |
| --- | --- | --- |
| `Dialog` | `lawn_ui::dialog::{Dialog, DialogTitle, DialogDescription, DialogFooter, DialogHeader}` | Modal dialog with backdrop blur & focus trap |
| `AlertDialog` | `lawn_ui::dialog::AlertDialog` | Modal alert with confirmation actions |
| `Sheet` | `lawn_ui::sheet::{Sheet, SheetSide}` | Off-canvas drawer (Left, Right, Top, Bottom) |
| `Toast` | `lawn_ui::toast::{Toast, ToastVariant}` | Floating notifications (Sonner style) |
| `Popover` | `lawn_ui::popover::Popover` | Anchored floating overlay |
| `Menu` | `lawn_ui::menu::{Menu, DropdownMenu}` | Floating context & dropdown menus |

### Navigation & Layout

| Component | Import | Notes |
| --- | --- | --- |
| `Tabs` | `lawn_ui::tabs::{Tabs, TabList, TabTrigger, TabContent}` | Tab bar and panels |
| `Sidebar` | `lawn_ui::sidebar::Sidebar` | Collapsible sidebar layout |
| `TitleBar` | `lawn_ui::TitleBar` | Platform window title bar with controls |
| `Breadcrumb` | `lawn_ui::breadcrumb::Breadcrumb` | Trail navigation |
| `Pagination` | `lawn_ui::pagination::Pagination` | Numbered page buttons |
| `Accordion` | `lawn_ui::accordion::Accordion` | Collapsible content sections |
| `Resizable` | `lawn_ui::layout::resizable::{ResizablePanelGroup, ResizablePanel}` | Draggable split panels |

### Settings Layout System

| Component | Import | Notes |
| --- | --- | --- |
| `SettingPage` | `lawn_ui::setting::SettingPage` | Complete settings page with search and categories |
| `SettingGroup` | `lawn_ui::setting::SettingGroup` | Logical group of settings with title |
| `SettingItem` | `lawn_ui::setting::SettingItem` | Row item with label, description, and control |
| `SettingField` | `lawn_ui::setting::SettingField` | Field container |

### Chat & Messaging (when feature = "chat")

| Component | Import | Notes |
| --- | --- | --- |
| `Message` | `lawn_ui::chat::{Message, MessageAlignment, MessageContent}` | Chat message row |
| `Bubble` | `lawn_ui::chat::{Bubble, BubbleVariant}` | Message text bubble |
| `Attachment` | `lawn_ui::chat::{Attachment, AttachmentContent}` | Media/file attachment preview |
| `MessageScroller` | `lawn_ui::chat::{MessageScroller, MessageScrollerState}` | Auto-scrolling virtual message list |

## Testing

Run tests with `cargo test -p glyph --offline --locked -- --skip updater::tests::test_live_github_api_check`.
For UI integration testing:
- Initialize `cx.update(lawn_ui::init);`
- Wrap windows in `lawn_ui::Root::new(view, window, cx)`
- Verify keyboard focus, Escape dismissal, and state persistence with normal Rust assertions.
