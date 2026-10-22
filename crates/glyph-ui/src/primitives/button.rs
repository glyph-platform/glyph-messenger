use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, ParentElement,
    Refineable, RenderOnce, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, px,
};
use std::rc::Rc;

use crate::icon::{Icon, IconSize};
use crate::primitives::traits::{Disableable, Selectable, Sizable, Size};
use crate::theme::ActiveTheme;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Default,
    Primary,
    Secondary,
    Destructive,
    Danger,
    Warning,
    Success,
    Outline,
    Ghost,
    Link,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonSize {
    XSmall, // h-6/7 px-2 text-xs
    Small,  // h-8 px-3 text-xs
    #[default]
    Default, // h-9 px-4 py-2 text-sm
    Large,  // h-10 px-8 text-base
    Icon,   // square icon button
}

pub trait ButtonVariants: Sized {
    fn with_variant(self, variant: ButtonVariant) -> Self;

    fn default_variant(self) -> Self {
        self.with_variant(ButtonVariant::Default)
    }

    fn primary(self) -> Self {
        self.with_variant(ButtonVariant::Primary)
    }

    fn secondary(self) -> Self {
        self.with_variant(ButtonVariant::Secondary)
    }

    fn destructive(self) -> Self {
        self.with_variant(ButtonVariant::Destructive)
    }

    fn danger(self) -> Self {
        self.with_variant(ButtonVariant::Danger)
    }

    fn warning(self) -> Self {
        self.with_variant(ButtonVariant::Warning)
    }

    fn success(self) -> Self {
        self.with_variant(ButtonVariant::Success)
    }

    fn outline(self) -> Self {
        self.with_variant(ButtonVariant::Outline)
    }

    fn ghost(self) -> Self {
        self.with_variant(ButtonVariant::Ghost)
    }

    fn link(self) -> Self {
        self.with_variant(ButtonVariant::Link)
    }
}

/// Modern Shadcn/UI Button for GPUI
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    variant: ButtonVariant,
    size: ButtonSize,
    label: Option<SharedString>,
    icon: Option<Icon>,
    disabled: bool,
    selected: bool,
    loading: bool,
    pill: bool,
    dropdown_caret: bool,
    tooltip: Option<SharedString>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    dropdown_menu: Option<(
        gpui::Anchor,
        Rc<
            dyn Fn(
                    crate::overlay::menu::Menu,
                    &mut Window,
                    &mut App,
                ) -> crate::overlay::menu::Menu
                + 'static,
        >,
    )>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            variant: ButtonVariant::Default,
            size: ButtonSize::Default,
            label: None,
            icon: None,
            disabled: false,
            selected: false,
            loading: false,
            pill: false,
            dropdown_caret: false,
            tooltip: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
            dropdown_menu: None,
        }
    }

    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    pub fn primary(mut self) -> Self {
        self.variant = ButtonVariant::Primary;
        self
    }

    pub fn secondary(mut self) -> Self {
        self.variant = ButtonVariant::Secondary;
        self
    }

    pub fn destructive(mut self) -> Self {
        self.variant = ButtonVariant::Destructive;
        self
    }

    pub fn danger(mut self) -> Self {
        self.variant = ButtonVariant::Danger;
        self
    }

    pub fn warning(mut self) -> Self {
        self.variant = ButtonVariant::Warning;
        self
    }

    pub fn success(mut self) -> Self {
        self.variant = ButtonVariant::Success;
        self
    }

    pub fn outline(mut self) -> Self {
        self.variant = ButtonVariant::Outline;
        self
    }

    pub fn ghost(mut self) -> Self {
        self.variant = ButtonVariant::Ghost;
        self
    }

    pub fn link(mut self) -> Self {
        self.variant = ButtonVariant::Link;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    pub fn dropdown_caret(mut self, caret: bool) -> Self {
        self.dropdown_caret = caret;
        self
    }

    pub fn dropdown_menu<F>(self, builder: F) -> Self
    where
        F: Fn(crate::overlay::menu::Menu, &mut Window, &mut App) -> crate::overlay::menu::Menu
            + 'static,
    {
        self.dropdown_menu_with_anchor(gpui::Anchor::TopLeft, builder)
    }

    pub fn dropdown_menu_with_anchor<F>(mut self, anchor: gpui::Anchor, builder: F) -> Self
    where
        F: Fn(crate::overlay::menu::Menu, &mut Window, &mut App) -> crate::overlay::menu::Menu
            + 'static,
    {
        self.dropdown_menu = Some((anchor, Rc::new(builder)));
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn xsmall(self) -> Self {
        self.size(ButtonSize::XSmall)
    }

    pub fn small(self) -> Self {
        self.size(ButtonSize::Small)
    }

    pub fn medium(self) -> Self {
        self.size(ButtonSize::Default)
    }

    pub fn large(self) -> Self {
        self.size(ButtonSize::Large)
    }

    pub fn icon_size(self) -> Self {
        self.size(ButtonSize::Icon)
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl ButtonVariants for Button {
    fn with_variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }
}

impl Sizable for Button {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = match size.into() {
            Size::XSmall => ButtonSize::XSmall,
            Size::Small => ButtonSize::Small,
            Size::Medium => ButtonSize::Default,
            Size::Large => ButtonSize::Large,
            Size::Custom(_) => ButtonSize::Default,
        };
        self
    }
}

impl Selectable for Button {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

impl Disableable for Button {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Button {
    fn render(mut self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some((anchor, builder)) = self.dropdown_menu.take() {
            let button_id = self.id.clone();
            let popover_id = ElementId::Name(format!("{}:popover", button_id).into());

            return gpui_base::Popover::new(popover_id)
                .anchor(anchor)
                .offset(px(4.))
                .trigger_with(move |is_open, _window, _cx| {
                    let mut btn = self;
                    if is_open {
                        btn.selected = true;
                    }
                    btn.into_any_element()
                })
                .content(move |_state, window, cx| {
                    let popover_entity = cx.entity().downgrade();
                    let close_fn = Rc::new(move |window: &mut Window, cx: &mut App| {
                        if let Some(popover) = popover_entity.upgrade() {
                            popover.update(cx, |state, cx| {
                                state.dismiss(window, cx);
                            });
                        }
                    });

                    let menu = builder(crate::overlay::menu::Menu::new(), window, cx);
                    menu.render(close_fn, window, cx)
                })
                .into_any_element();
        }

        let theme = cx.theme();

        let is_icon_only = self.icon.is_some() && self.label.is_none() && self.children.is_empty();
        let is_small = self.size == ButtonSize::Small;

        let radius = if self.pill {
            px(9999.)
        } else {
            match self.size {
                ButtonSize::Small => theme.radius_sm,
                ButtonSize::Large => theme.radius_lg,
                _ => theme.radius,
            }
        };

        let mut el = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded(radius)
            .font_weight(gpui::FontWeight::MEDIUM)
            .cursor_pointer()
            .flex_shrink_0();

        // Size rules
        el = match self.size {
            ButtonSize::XSmall => {
                if is_icon_only {
                    el.size(px(24.))
                } else {
                    el.h(px(24.)).px_2().text_xs()
                }
            }
            ButtonSize::Small => {
                if is_icon_only {
                    el.size(px(32.))
                } else {
                    el.h(px(32.)).px_3().text_xs()
                }
            }
            ButtonSize::Large => {
                if is_icon_only {
                    el.size(px(40.))
                } else {
                    el.h(px(40.)).px_8().text_base()
                }
            }
            ButtonSize::Icon => el.size(px(36.)),
            ButtonSize::Default => {
                if is_icon_only {
                    el.size(px(36.))
                } else {
                    el.h(px(36.)).px_4().text_sm()
                }
            }
        };

        // Variant rules
        el = match self.variant {
            ButtonVariant::Default | ButtonVariant::Primary => {
                el.bg(theme.primary).text_color(theme.primary_foreground).hover(|s| s.opacity(0.9))
            }
            ButtonVariant::Secondary => el
                .bg(theme.secondary)
                .text_color(theme.secondary_foreground)
                .hover(|s| s.opacity(0.8)),
            ButtonVariant::Destructive | ButtonVariant::Danger => el
                .bg(theme.destructive)
                .text_color(theme.destructive_foreground)
                .hover(|s| s.opacity(0.9)),
            ButtonVariant::Warning => {
                el.bg(theme.warning).text_color(theme.background).hover(|s| s.opacity(0.9))
            }
            ButtonVariant::Success => el
                .bg(theme.chart_bullish)
                .text_color(theme.primary_foreground)
                .hover(|s| s.opacity(0.9)),
            ButtonVariant::Outline => el
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .text_color(theme.foreground)
                .hover(|s| s.bg(theme.accent).text_color(theme.accent_foreground)),
            ButtonVariant::Ghost => el
                .text_color(theme.foreground)
                .hover(|s| s.bg(theme.accent).text_color(theme.accent_foreground)),
            ButtonVariant::Link => el.text_color(theme.primary).hover(|s| s.underline()),
        };

        // Selected state
        if self.selected {
            el = el.bg(theme.accent).text_color(theme.accent_foreground);
        }

        // Disabled state
        if self.disabled || self.loading {
            el = el.opacity(0.5).cursor_not_allowed();
        } else if let Some(on_click) = self.on_click {
            el = el.on_click(move |event, window, cx| {
                (on_click)(event, window, cx);
            });
        }

        // Custom styling refinements
        el = el.map(|mut el| {
            el.style().refine(&self.style);
            el
        });

        // Icon child
        if let Some(mut icon) = self.icon {
            let icon_sz = if is_small { IconSize::Sm } else { IconSize::Md };
            icon = icon.size(icon_sz);
            el = el.child(icon);
        }

        // Label child
        if let Some(label) = self.label {
            el = el.child(label);
        }

        // Dropdown caret
        if self.dropdown_caret {
            let icon_sz = if is_small { IconSize::Sm } else { IconSize::Md };
            el = el.child(
                Icon::new(crate::icon::IconName::ChevronDown)
                    .size(icon_sz)
                    .text_color(theme.muted_foreground),
            );
        }

        // Tooltip
        if let Some(tooltip) = self.tooltip {
            el = el.tooltip(move |window, cx| {
                crate::overlay::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            });
        }

        // Other children
        el.children(self.children).into_any_element()
    }
}

/// Group of adjacent buttons sharing a single visual container.
#[derive(IntoElement)]
pub struct ButtonGroup {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl ButtonGroup {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into(), style: StyleRefinement::default(), children: Vec::new() }
    }
}

impl ParentElement for ButtonGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for ButtonGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ButtonGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .id(self.id)
            .flex()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted.opacity(0.35))
            .p_0p5()
            .gap_1()
            .map(|mut el| {
                el.style().refine(&self.style);
                el
            })
            .children(self.children)
    }
}
