pub use gpui;
use gpui::{App, ClickEvent, Refineable as _, Styled, Window};

pub mod assets;
pub mod icon_name;

pub fn application() -> gpui::Application {
    gpui::Application::new()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    TopCenter,
    BottomCenter,
    LeftCenter,
    RightCenter,
}

macro_rules! font_weight {
    ($method:ident, $weight:ident) => {
        fn $method(self) -> Self {
            self.font_weight(gpui::FontWeight::$weight)
        }
    };
}

pub trait StyledExt: gpui::Styled + Sized {
    fn refine_style(mut self, style: &gpui::StyleRefinement) -> Self {
        self.style().refine(style);
        self
    }

    fn h_flex(self) -> Self {
        self.flex().flex_row()
    }
    fn v_flex(self) -> Self {
        self.flex().flex_col()
    }

    font_weight!(font_thin, THIN);
    font_weight!(font_extralight, EXTRA_LIGHT);
    font_weight!(font_light, LIGHT);
    font_weight!(font_normal, NORMAL);
    font_weight!(font_medium, MEDIUM);
    font_weight!(font_semibold, SEMIBOLD);
    font_weight!(font_bold, BOLD);
    font_weight!(font_extrabold, EXTRA_BOLD);
    font_weight!(font_black, BLACK);
}
impl<E: gpui::Styled> StyledExt for E {}

pub trait InteractiveElementExt: gpui::InteractiveElement {
    fn on_double_click(
        mut self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self
    where
        Self: Sized,
    {
        self.interactivity().on_click(move |event, window, cx| {
            if event.click_count() == 2 {
                listener(event, window, cx);
            }
        });
        self
    }
}
impl<E: gpui::InteractiveElement> InteractiveElementExt for E {}

pub fn h_flex() -> gpui::Div {
    gpui::div().flex().flex_row()
}

pub fn v_flex() -> gpui::Div {
    gpui::div().flex().flex_col()
}

pub mod chat;
pub mod forms;
pub mod icon;
pub mod layout;
pub mod overlay;
pub mod primitives;
pub mod settings;
pub mod theme;

// Submodule aliases for direct path compatibility
pub mod attachment {
    pub use crate::chat::attachment::*;
}
pub mod avatar {
    pub use crate::primitives::avatar::*;
}
pub mod badge {
    pub use crate::primitives::badge::*;
}
pub mod base {
    pub use crate::InteractiveElementExt;
    pub use crate::layout::resizable::ResizeHandleRenderer;
}
pub mod bubble {
    pub use crate::chat::bubble::*;
}
pub mod button {
    pub use crate::primitives::button::*;
}
pub mod card {
    pub use crate::primitives::card::*;
}
pub mod checkbox {
    pub use crate::primitives::checkbox::*;
}
pub mod dialog {
    pub use crate::overlay::alert_dialog::*;
    pub use crate::overlay::dialog::*;
}
pub mod empty {
    pub use crate::primitives::empty::*;
}
pub mod form {
    pub use crate::forms::field::*;
}
pub mod input {
    pub use crate::forms::input::*;
    pub use crate::forms::textarea::*;
}
pub mod menu {
    pub use crate::overlay::menu::*;
}
pub mod message {
    pub use crate::chat::message::*;
}
pub mod message_scroller {
    pub use crate::chat::message_scroller::*;
}
pub mod popover {
    pub use crate::overlay::popover::*;
}
pub mod searchable_list {
    pub use crate::primitives::traits::SearchableListItem;
}
pub mod separator {
    pub use crate::primitives::separator::*;
}
pub mod setting {
    pub use crate::settings::*;
}
pub mod sheet {
    pub use crate::overlay::sheet::*;
}
pub mod sidebar {
    pub use crate::layout::sidebar::*;
}
pub mod skeleton {
    pub use crate::primitives::skeleton::*;
}
pub mod switch {
    pub use crate::primitives::switch::*;
}
pub mod tabs {
    pub use crate::layout::tabs::*;
}
pub mod tooltip {
    pub use crate::overlay::tooltip::*;
}

pub use chat::{
    Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle, Bubble,
    BubbleVariant, Message, MessageAlignment, MessageContent, MessageFooter, MessageHeader,
    MessageScroller, MessageScrollerState,
};
pub use forms::{Field, Input, InputEvent, InputState, Textarea, TextareaState};
pub use icon::{Icon, IconSize};
pub use icon_name::{IconName, IconNamed};
pub use layout::{
    ResizablePanel, ResizablePanelGroup, ScrollArea, Sidebar, SidebarContent, SidebarFooter,
    SidebarGroup, SidebarGroupLabel, SidebarHeader, SidebarMenuButton, Tabs, TabsContent, TabsList,
    TabsTrigger, TitleBar, center, h_resizable, resizable_panel, v_resizable,
};
pub use overlay::{
    AlertDialog, ContextMenuExt, Dialog, DialogButtonProps, DialogContent, DialogDescription,
    DialogFooter, DialogHeader, DialogTitle, DropdownMenu, Menu, Notification, Popover,
    PopupMenuItem, Root, Sheet, SheetContent, SheetDescription, SheetFooter, SheetHeader,
    SheetSide, SheetTitle, Tooltip, WindowExt,
};
pub use primitives::{
    Avatar, AvatarSize, Badge, BadgeVariant, Button, ButtonSize, ButtonVariant, ButtonVariants,
    Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle, Checkbox, Disableable,
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle, Orientation,
    PresenceStatus, SearchableListItem, Selectable, Separator, Side, Sizable, Size, Skeleton,
    Switch, ThemeMode,
};
pub use settings::{
    NumberFieldOptions, SelectIndex, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
};
pub use theme::{ActiveTheme, Theme, ThemeAppearance, ThemeColors, ThemeRadius};

/// Initializes `glyph-ui`.
pub fn init(cx: &mut gpui::App) {
    if !cx.has_global::<Theme>() {
        Theme::set_global(cx, Theme::dark());
    }
}
