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
    pub fn render_main_layout(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (sidebar_side, is_card, shadow) = {
            let prefs = Preferences::global(cx);
            (prefs.sidebar_side, prefs.layout_style.is_card(), prefs.shadow)
        };
        let is_left = sidebar_side.is_left();
        let resizable_id = if is_left {
            "main-layout-left"
        } else {
            "main-layout-right"
        };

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
                .child(self.render_sidebar(cx))
        } else {
            div()
                .id("sidebar-pane")
                .size_full()
                .bg(cx.theme().tokens.sidebar)
                .overflow_hidden()
                .child(self.render_sidebar(cx))
        };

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
                .child(self.render_conversation(window, cx))
        } else {
            div()
                .id("conversation-pane")
                .size_full()
                .bg(cx.theme().background)
                .overflow_hidden()
                .child(self.render_conversation(window, cx))
        };

        if self.sidebar_collapsed {
            let outer = div().flex_1().size_full();
            return if is_card {
                outer.px_2().pb_2().child(conversation_content)
            } else {
                outer.child(conversation_content)
            };
        }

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
                        .child(
                            div()
                                .w(px(2.))
                                .h(px(24.))
                                .rounded_full()
                                .bg(if active {
                                    cx.theme().primary
                                } else {
                                    cx.theme().border
                                }),
                        )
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
                        .child(
                            div()
                                .w(px(1.))
                                .h_full()
                                .bg(if active {
                                    cx.theme().primary
                                } else {
                                    cx.theme().border
                                }),
                        )
                        .hover(|s| s.bg(cx.theme().primary.opacity(0.15)))
                        .into_any_element(),
                )
            }
        });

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
        } else {
            group = group
                .child(resizable_panel().child(conversation_content))
                .child(
                    resizable_panel()
                        .size(self.sidebar_width)
                        .size_range(px(220.)..px(600.))
                        .child(sidebar_content),
                );
        }

        let outer = div().flex_1().size_full();
        if is_card {
            outer.px_2().pb_2().child(group)
        } else {
            outer.child(group)
        }
    }
}
