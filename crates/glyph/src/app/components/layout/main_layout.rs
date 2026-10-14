use std::rc::Rc;

use gpui_kit::base::ResizeHandleRenderer;
use gpui_kit::component::{ActiveTheme, h_resizable, resizable_panel};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

impl GlyphApp {
    /// Renders the primary application layout containing the sidebar and conversation view.
    ///
    /// Adapts between card-based floating block style and seamless split-pane style,
    /// supports left/right positioning of the sidebar, and integrates a draggable
    /// splitter handle with persistent width updates.
    pub fn render_main_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (sidebar_side, is_card, shadow) = {
            let prefs = Preferences::global(cx);
            (prefs.sidebar_side, prefs.layout_style.is_card(), prefs.shadow)
        };
        let is_left = sidebar_side.is_left();
        let resizable_id = if is_left { "main-layout-left" } else { "main-layout-right" };

        let sidebar_content = if is_card {
            div()
                .id("sidebar-block")
                .size_full()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().tokens.sidebar)
                .overflow_hidden()
                .when(shadow, |this| this.shadow_sm())
                .child(self.store.sidebar.clone())
        } else {
            div()
                .id("sidebar-pane")
                .size_full()
                .bg(cx.theme().tokens.sidebar)
                .overflow_hidden()
                .child(self.store.sidebar.clone())
        };

        let conversation = self.render_conversation(window, cx);
        let conversation_content = if is_card {
            div()
                .id("conversation-block")
                .size_full()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .overflow_hidden()
                .when(shadow, |this| this.shadow_sm())
                .child(conversation)
        } else {
            div()
                .id("conversation-pane")
                .size_full()
                .bg(cx.theme().background)
                .overflow_hidden()
                .child(conversation)
        };

        let has_inspector = !self.store.inspector_stack.is_empty();
        let inspector_content = if has_inspector {
            let insp = self.render_inspector(window, cx);
            if is_card {
                Some(
                    div()
                        .id("inspector-block")
                        .size_full()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .when(shadow, |this| this.shadow_sm())
                        .child(insp),
                )
            } else {
                Some(
                    div()
                        .id("inspector-pane")
                        .size_full()
                        .bg(cx.theme().background)
                        .overflow_hidden()
                        .child(insp),
                )
            }
        } else {
            None
        };

        let handle_appearance: ResizeHandleRenderer = Rc::new(move |cx_handle, _, cx| {
            let active = cx_handle.is_active();
            if is_card {
                Some(
                    div()
                        .id("block-splitter-handle")
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_col_resize()
                        .child(div().w(px(2.)).h(px(24.)).rounded_full().bg(if active {
                            cx.theme().primary
                        } else {
                            cx.theme().border
                        }))
                        .hover(|s| s.bg(cx.theme().primary.opacity(0.15)))
                        .into_any_element(),
                )
            } else {
                Some(
                    div()
                        .id("pane-splitter-handle")
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_col_resize()
                        .child(div().w(px(1.)).h_full().bg(if active {
                            cx.theme().primary
                        } else {
                            cx.theme().border
                        }))
                        .hover(|s| s.bg(cx.theme().primary.opacity(0.15)))
                        .into_any_element(),
                )
            }
        });

        if self.sidebar_collapsed {
            let outer = div().flex_1().size_full();
            if let Some(insp) = inspector_content {
                let collapsed_group = h_resizable("collapsed-inspector-layout")
                    .with_handle_appearance(handle_appearance)
                    .child(resizable_panel().child(conversation_content))
                    .child(
                        resizable_panel()
                            .size(px(320.))
                            .size_range(px(260.)..px(500.))
                            .child(insp),
                    );
                return if is_card {
                    outer.px_2().pb_2().child(collapsed_group)
                } else {
                    outer.child(collapsed_group)
                };
            }
            return if is_card {
                outer.px_2().pb_2().child(conversation_content)
            } else {
                outer.child(conversation_content)
            };
        }

        let view = cx.entity().clone();
        let mut group = h_resizable(resizable_id)
            .with_handle_appearance(handle_appearance)
            .on_resize(move |state, _window, cx| {
                let sizes = state.read(cx).sizes().clone();
                let sidebar_ix = if is_left { 0 } else { 1 };
                if let Some(&w) = sizes.get(sidebar_ix) {
                    view.update(cx, |this, cx| {
                        this.set_sidebar_width(w, cx);
                    });
                }
            });

        if is_left {
            group = group
                .child(
                    resizable_panel()
                        .size(self.sidebar_width)
                        .size_range(px(220.)..px(600.))
                        .child(sidebar_content),
                )
                .child(resizable_panel().child(conversation_content));
            if let Some(insp) = inspector_content {
                group = group.child(
                    resizable_panel()
                        .size(px(320.))
                        .size_range(px(260.)..px(500.))
                        .child(insp),
                );
            }
        } else {
            if let Some(insp) = inspector_content {
                group = group.child(
                    resizable_panel()
                        .size(px(320.))
                        .size_range(px(260.)..px(500.))
                        .child(insp),
                );
            }
            group = group.child(resizable_panel().child(conversation_content)).child(
                resizable_panel()
                    .size(self.sidebar_width)
                    .size_range(px(220.)..px(600.))
                    .child(sidebar_content),
            );
        }

        let outer = div().flex_1().size_full();
        if is_card { outer.px_2().pb_2().child(group) } else { outer.child(group) }
    }
}
