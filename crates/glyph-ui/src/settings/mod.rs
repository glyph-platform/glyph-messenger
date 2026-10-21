use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::icon::{Icon, IconName};
use crate::primitives::separator::Separator;
use crate::primitives::switch::Switch;
use crate::theme::ActiveTheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SelectIndex {
    pub page_ix: usize,
    pub group_ix: Option<usize>,
}

pub struct RenderOptions;

#[derive(Clone, Copy, Debug)]
pub struct NumberFieldOptions {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Default for NumberFieldOptions {
    fn default() -> Self {
        Self { min: f64::MIN, max: f64::MAX, step: 1.0 }
    }
}

pub enum SettingFieldKind {
    Switch {
        get: Rc<dyn Fn(&App) -> bool>,
        set: Rc<dyn Fn(bool, &mut App)>,
    },
    Dropdown {
        options: Vec<(SharedString, SharedString)>,
        get: Rc<dyn Fn(&App) -> SharedString>,
        set: Rc<dyn Fn(SharedString, &mut App)>,
    },
    Number {
        render_fn: Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>,
    },
    Input {
        get: Rc<dyn Fn(&App) -> SharedString>,
        set: Rc<dyn Fn(SharedString, &mut App)>,
    },
    Custom(Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>),
}

pub struct SettingField {
    kind: SettingFieldKind,
    default_value: Option<SharedString>,
}

impl SettingField {
    pub fn switch<G, S>(get: G, set: S) -> Self
    where
        G: Fn(&App) -> bool + 'static,
        S: Fn(bool, &mut App) + 'static,
    {
        Self {
            kind: SettingFieldKind::Switch { get: Rc::new(get), set: Rc::new(set) },
            default_value: None,
        }
    }

    pub fn dropdown<G, S>(options: Vec<(SharedString, SharedString)>, get: G, set: S) -> Self
    where
        G: Fn(&App) -> SharedString + 'static,
        S: Fn(SharedString, &mut App) + 'static,
    {
        Self {
            kind: SettingFieldKind::Dropdown { options, get: Rc::new(get), set: Rc::new(set) },
            default_value: None,
        }
    }

    pub fn scrollable_dropdown<G, S>(
        options: Vec<(SharedString, SharedString)>,
        get: G,
        set: S,
    ) -> Self
    where
        G: Fn(&App) -> SharedString + 'static,
        S: Fn(SharedString, &mut App) + 'static,
    {
        Self::dropdown(options, get, set)
    }

    pub fn number_input<G, S>(_options: NumberFieldOptions, get: G, set: S) -> Self
    where
        G: Fn(&App) -> f64 + 'static,
        S: Fn(f64, &mut App) + 'static,
    {
        let get = Rc::new(get);
        let _set = Rc::new(set);
        let render_fn = Rc::new(move |_window: &mut Window, cx: &mut App| {
            let val = get(cx);
            div()
                .px_3()
                .py_1p5()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(format!("{val}"))
                .into_any_element()
        });
        Self { kind: SettingFieldKind::Number { render_fn }, default_value: None }
    }

    pub fn input<G, S>(get: G, set: S) -> Self
    where
        G: Fn(&App) -> SharedString + 'static,
        S: Fn(SharedString, &mut App) + 'static,
    {
        Self {
            kind: SettingFieldKind::Input { get: Rc::new(get), set: Rc::new(set) },
            default_value: None,
        }
    }

    pub fn render<F, E>(f: F) -> Self
    where
        E: IntoElement,
        F: Fn(&RenderOptions, &mut Window, &mut App) -> E + 'static,
    {
        Self {
            kind: SettingFieldKind::Custom(Rc::new(move |w, cx| {
                f(&RenderOptions, w, cx).into_any_element()
            })),
            default_value: None,
        }
    }

    pub fn default_value(mut self, val: impl ToString) -> Self {
        self.default_value = Some(val.to_string().into());
        self
    }
}

pub struct SettingItem {
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub field: SettingField,
    pub keywords: Vec<SharedString>,
}

impl SettingItem {
    pub fn new(label: impl Into<SharedString>, field: SettingField) -> Self {
        Self { label: label.into(), description: None, field, keywords: Vec::new() }
    }

    pub fn render<F, E>(f: F) -> Self
    where
        E: IntoElement,
        F: Fn(&RenderOptions, &mut Window, &mut App) -> E + 'static,
    {
        Self {
            label: "".into(),
            description: None,
            field: SettingField::render(f),
            keywords: Vec::new(),
        }
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn keywords<I, S>(mut self, keywords: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<SharedString>,
    {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }
}

pub struct SettingGroup {
    pub title: Option<SharedString>,
    pub description: Option<SharedString>,
    pub items: Vec<SettingItem>,
}

impl Default for SettingGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingGroup {
    pub fn new() -> Self {
        Self { title: None, description: None, items: Vec::new() }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn item(mut self, item: SettingItem) -> Self {
        self.items.push(item);
        self
    }
}

pub struct SettingPage {
    pub title: SharedString,
    pub icon: Option<IconName>,
    pub description: Option<SharedString>,
    pub default_open: bool,
    pub groups: Vec<SettingGroup>,
}

impl SettingPage {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            icon: None,
            description: None,
            default_open: true,
            groups: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn description(mut self, desc: impl Into<SharedString>) -> Self {
        self.description = Some(desc.into());
        self
    }

    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    pub fn group(mut self, group: SettingGroup) -> Self {
        self.groups.push(group);
        self
    }
}

#[derive(IntoElement)]
pub struct Settings {
    id: ElementId,
    sidebar_width: Pixels,
    selected_index: SelectIndex,
    pages: Vec<SettingPage>,
}

impl Settings {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: ElementId::from(id.into()),
            sidebar_width: px(220.),
            selected_index: SelectIndex::default(),
            pages: Vec::new(),
        }
    }

    pub fn sidebar_width(mut self, width: Pixels) -> Self {
        self.sidebar_width = width;
        self
    }

    pub fn default_selected_index(mut self, index: SelectIndex) -> Self {
        self.selected_index = index;
        self
    }

    pub fn page(mut self, page: SettingPage) -> Self {
        self.pages.push(page);
        self
    }
}

impl RenderOnce for Settings {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        let selected_page_ix = self.selected_index.page_ix.min(self.pages.len().saturating_sub(1));

        // Sidebar navigation items
        let nav_items = self.pages.iter().enumerate().map(|(ix, p)| {
            let is_selected = ix == selected_page_ix;
            let title = p.title.clone();
            let icon = p.icon;

            div()
                .id(gpui::SharedString::from(format!("settings-nav-{}", ix)))
                .flex()
                .items_center()
                .gap_2p5()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .cursor_pointer()
                .text_sm()
                .when(is_selected, |this| {
                    this.bg(theme.accent)
                        .text_color(theme.accent_foreground)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                })
                .when(!is_selected, |this| {
                    this.text_color(theme.muted_foreground)
                        .hover(|s| s.bg(theme.accent.opacity(0.5)).text_color(theme.foreground))
                })
                .when_some(icon, |this, ic| {
                    this.child(Icon::new(ic).small().text_color(if is_selected {
                        theme.accent_foreground
                    } else {
                        theme.muted_foreground
                    }))
                })
                .child(div().flex_1().child(title))
        });

        // Content of selected page
        let active_page = self.pages.get(selected_page_ix);
        let content = if let Some(page) = active_page {
            div()
                .flex()
                .flex_col()
                .gap_6()
                .p_6()
                .max_w(px(720.))
                // Page header
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xl()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(theme.foreground)
                                .child(page.title.clone()),
                        )
                        .when_some(page.description.clone(), |this, desc| {
                            this.child(
                                div().text_sm().text_color(theme.muted_foreground).child(desc),
                            )
                        }),
                )
                // Groups
                .children(page.groups.iter().enumerate().map(|(g_ix, group)| {
                    div()
                        .id(gpui::SharedString::from(format!("settings-group-{}", g_ix)))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .when_some(group.title.clone(), |this, title| {
                            this.child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.muted_foreground)
                                    .child(title),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .rounded_xl()
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.card)
                                .overflow_hidden()
                                .children(group.items.iter().enumerate().map(|(i_ix, item)| {
                                    let is_last = i_ix + 1 == group.items.len();
                                    let label = item.label.clone();
                                    let desc = item.description.clone();

                                    div()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .p_4()
                                                .gap_4()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .font_weight(
                                                                    gpui::FontWeight::MEDIUM,
                                                                )
                                                                .text_color(theme.foreground)
                                                                .child(label),
                                                        )
                                                        .when_some(desc, |this, d| {
                                                            this.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(
                                                                        theme.muted_foreground,
                                                                    )
                                                                    .child(d),
                                                            )
                                                        }),
                                                )
                                                .child(match &item.field.kind {
                                                    SettingFieldKind::Switch { get, set } => {
                                                        let val = get(cx);
                                                        let set = set.clone();
                                                        Switch::new(gpui::SharedString::from(format!(
                                                            "switch-{}-{}",
                                                            g_ix, i_ix
                                                        )))
                                                        .checked(val)
                                                        .on_click(move |checked, _window, cx| {
                                                            set(*checked, cx);
                                                        })
                                                        .into_any_element()
                                                    }
                                                    SettingFieldKind::Dropdown {
                                                        options,
                                                        get,
                                                        set: _,
                                                    } => {
                                                        let val = get(cx);
                                                        let label = options
                                                            .iter()
                                                            .find(|(k, _)| k == &val)
                                                            .map(|(_, l)| l.clone())
                                                            .unwrap_or(val);
                                                        div()
                                                            .px_3()
                                                            .py_1p5()
                                                            .rounded(theme.radius)
                                                            .bg(theme.muted)
                                                            .text_sm()
                                                            .text_color(theme.foreground)
                                                            .child(label)
                                                            .into_any_element()
                                                    }
                                                    SettingFieldKind::Number { render_fn } => {
                                                        render_fn(window, cx)
                                                    }
                                                    SettingFieldKind::Input { get, set: _ } => {
                                                        let val = get(cx);
                                                        div()
                                                            .px_3()
                                                            .py_1p5()
                                                            .rounded(theme.radius)
                                                            .bg(theme.input)
                                                            .text_sm()
                                                            .child(val)
                                                            .into_any_element()
                                                    }
                                                    SettingFieldKind::Custom(f) => f(window, cx),
                                                }),
                                        )
                                        .when(!is_last, |this| this.child(Separator::horizontal()))
                                })),
                        )
                }))
        } else {
            div()
        };

        div()
            .id(self.id)
            .size_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(self.sidebar_width)
                    .h_full()
                    .border_r_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar_background)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(nav_items),
            )
            .child(
                div()
                    .id("settings-scroll-content")
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .child(content),
            )
    }
}
