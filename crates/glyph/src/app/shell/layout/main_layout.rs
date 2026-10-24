use std::rc::Rc;

use lawn_ui::base::{ResizeHandleRenderer, Sheet as SheetHost};
use lawn_ui::{
    ActiveTheme, Button, IconName, Sheet, SheetSide, h_resizable, resizable_panel, v_flex,
};
use gpui::{
    Context, Div, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Styled,
    Window, div, prelude::*, px,
};

use crate::app::state::GlyphApp;
use crate::prefs::Preferences;

/// Keep a readable conversation before docking an auxiliary collection.
pub fn workspace_is_narrow(window: &Window) -> bool {
    window.viewport_size().width < window.rem_size() * 60.
}

fn workspace_pane(
    id: &'static str,
    is_card: bool,
    shadow: bool,
    cx: &gpui::App,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .min_w_0()
        .min_h_0()
        .when(is_card, |pane| {
            pane.rounded(cx.theme().radius_lg)
                .border_1()
                .border_color(cx.theme().border)
                .when(shadow, |pane| pane.shadow_sm())
        })
        .overflow_hidden()
}

impl GlyphApp {
    pub fn workspace_sidebar_is_open(&self, window: &mut Window, _cx: &mut Context<Self>) -> bool {
        if workspace_is_narrow(window) {
            self.workspace_sidebar_open
        } else {
            !self.state().sidebar_collapsed
        }
    }

    /// One list command for the title bar, rail, and keyboard shortcut.
    pub fn toggle_workspace_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if workspace_is_narrow(window) {
            let was_open = self.workspace_sidebar_open;
            self.workspace_sidebar_open = !was_open;
            if was_open {
                self.focus_workspace_conversation(window, cx);
            } else {
                let focus = self.store.sidebar.read(cx).search.read(cx).focus_handle(cx);
                cx.on_next_frame(window, move |this, window, cx| {
                    if this.workspace_sidebar_open && workspace_is_narrow(window) {
                        focus.focus(window, cx);
                    }
                });
            }
            cx.notify();
        } else {
            self.toggle_sidebar(cx);
        }
    }

    pub fn dismiss_workspace_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace_sidebar_open = false;
        self.focus_workspace_conversation(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_workspace_conversation(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(room) = self.store.chat_slot.active_entity() {
            let focus = room.read(cx).composer.read(cx).focus_handle(cx);
            focus.focus(window, cx);
        }
    }

    /// Dock panes when there is room; retain the conversation under temporary sheets.
    pub fn render_main_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let prefs = Preferences::global(cx);
        let (is_left, is_card, shadow) =
            (prefs.sidebar_side.is_left(), prefs.layout_style.is_card(), prefs.shadow);
        let rem = window.rem_size();
        let available =
            (window.viewport_size().width - rem * (64. / 14.) - if is_card { rem } else { px(0.) })
                .max(rem);
        let conversation_min = (rem * 26.).min(available);
        let sidebar_min = rem * 16.;
        let sidebar_max = rem * 30.;
        let inspector_min = rem * 18.;
        let inspector_default = rem * 20.;
        let has_inspector = !self.store.inspector_stack.is_empty();
        let dock_sidebar = !workspace_is_narrow(window) && !self.state().sidebar_collapsed;
        let dock_inspector = has_inspector
            && !workspace_is_narrow(window)
            && available
                >= conversation_min
                    + inspector_min
                    + if dock_sidebar { sidebar_min } else { px(0.) };
        let show_sidebar_sheet =
            workspace_is_narrow(window) && self.workspace_sidebar_is_open(window, cx);
        if !has_inspector || dock_inspector || show_sidebar_sheet {
            self.workspace_inspector_sheet = None;
        }
        let sidebar_limit =
            (available - conversation_min - if dock_inspector { inspector_min } else { px(0.) })
                .max(sidebar_min)
                .min(sidebar_max);
        let sidebar_width = self.state().sidebar_width.clamp(sidebar_min, sidebar_limit);
        let inspector_width = if dock_inspector {
            inspector_default.min(
                available - conversation_min - if dock_sidebar { sidebar_width } else { px(0.) },
            )
        } else {
            inspector_default
        };

        let mut sidebar = Some(
            workspace_pane("sidebar-pane", is_card, shadow, cx)
                .bg(cx.theme().tokens.sidebar)
                .child(self.store.sidebar.clone()),
        );
        let conversation = self.render_conversation(window, cx);
        let conversation = workspace_pane("conversation-pane", is_card, shadow, cx)
            .bg(cx.theme().background)
            .child(conversation);
        let mut inspector = has_inspector.then(|| {
            let content = self.render_inspector(window, cx);
            workspace_pane("inspector-pane", is_card && dock_inspector, shadow, cx)
                .bg(cx.theme().tokens.sidebar)
                .child(content)
        });
        let handle_appearance: ResizeHandleRenderer = Rc::new(move |handle, _, cx| {
            Some(
                div()
                    .id("workspace-splitter")
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_col_resize()
                    .child(
                        div()
                            // A physical separator between two layout regions.
                            .w(px(1.))
                            .h_full()
                            .bg(if handle.is_active() {
                                cx.theme().primary
                            } else {
                                cx.theme().border
                            }),
                    )
                    .hover(|style| style.bg(cx.theme().muted))
                    .into_any_element(),
            )
        });
        // A topology change must not assign a remembered width to a different pane.
        let id = match (is_left, dock_sidebar, dock_inspector) {
            (true, true, true) => "workspace-left-three",
            (false, true, true) => "workspace-right-three",
            (true, true, false) => "workspace-left-two",
            (false, true, false) => "workspace-right-two",
            (true, false, true) => "workspace-conversation-inspector",
            (false, false, true) => "workspace-inspector-conversation",
            (_, false, false) => "workspace-conversation",
        };
        let view = cx.entity();
        let mut group = h_resizable(id).with_handle_appearance(handle_appearance).on_resize(
            move |state, _, cx| {
                if !dock_sidebar {
                    return;
                }
                let sizes = state.read(cx).sizes();
                let sidebar_ix = if is_left {
                    0
                } else if dock_inspector {
                    2
                } else {
                    1
                };
                if let Some(&width) = sizes.get(sidebar_ix) {
                    view.update(cx, |this, cx| this.set_sidebar_width(width, cx));
                }
            },
        );
        if dock_sidebar && is_left {
            group = group.child(
                resizable_panel()
                    .size(sidebar_width)
                    .size_range(sidebar_min..sidebar_limit)
                    .fixed()
                    .child(sidebar.take().unwrap()),
            );
        }
        if dock_inspector && !is_left {
            group = group.child(
                resizable_panel()
                    .size(inspector_width)
                    .size_range(inspector_min..rem * 30.)
                    .fixed()
                    .child(inspector.take().unwrap()),
            );
        }
        group = group
            .child(resizable_panel().size_range(conversation_min..Pixels::MAX).child(conversation));
        if dock_inspector && is_left {
            group = group.child(
                resizable_panel()
                    .size(inspector_width)
                    .size_range(inspector_min..rem * 30.)
                    .fixed()
                    .child(inspector.take().unwrap()),
            );
        }
        if dock_sidebar && !is_left {
            group = group.child(
                resizable_panel()
                    .size(sidebar_width)
                    .size_range(sidebar_min..sidebar_limit)
                    .fixed()
                    .child(sidebar.take().unwrap()),
            );
        }
        let mut workspace = div()
            .relative()
            .size_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .when(is_card, |workspace| workspace.px_2().pb_2())
            .child(group);
        if show_sidebar_sheet {
            let focus = self.store.sidebar.read(cx).focus_handle.clone();
            let view = cx.entity();
            let close_view = view.clone();
            workspace = workspace.child(
                SheetHost::new(cx)
                    .focus_handle(focus)
                    .overlay(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(cx.theme().background.opacity(0.56))
                            .occlude(),
                    )
                    .surface(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .when(is_left, |surface| surface.left_0())
                            .when(!is_left, |surface| surface.right_0())
                            .occlude()
                            .child(
                                Sheet::new()
                                    .side(if is_left { SheetSide::Left } else { SheetSide::Right })
                                    .size((rem * 20.).min(available))
                                    .p_0()
                                    .gap_0()
                                    .child(
                                        v_flex()
                                            .size_full()
                                            .child(
                                                div().flex().justify_end().px_3().pt_2().child(
                                                    Button::new("close-sidebar-overlay")
                                                        .ghost()
                                                        .small()
                                                        .icon(IconName::Close)
                                                        .tooltip("Закрыть список (Esc)")
                                                        .on_click(move |_, window, cx| {
                                                            close_view.update(cx, |this, cx| {
                                                                this.dismiss_workspace_sidebar(
                                                                    window, cx,
                                                                )
                                                            });
                                                        }),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_h_0()
                                                    .child(sidebar.take().unwrap()),
                                            ),
                                    ),
                            ),
                    )
                    .request_close(move |window, cx| {
                        view.update(cx, |this, cx| this.dismiss_workspace_sidebar(window, cx));
                    }),
            );
        } else if has_inspector && !dock_inspector {
            use gpui_transit::NavFocusable;

            let route = self.store.inspector_stack.active_entity().unwrap();
            let route_id = route.entity_id();
            let route_focus = route.read(cx).focus_handle(cx);
            let focus = match &self.workspace_inspector_sheet {
                Some((id, focus)) if *id == route_id => focus.clone(),
                _ => {
                    let focus = route_focus.unwrap_or_else(|| cx.focus_handle());
                    self.workspace_inspector_sheet = Some((route_id, focus.clone()));
                    let mounted_focus = focus.clone();
                    // Keep the handle in the feature owner across retained renders;
                    // only the newly presented route requests focus after mounting.
                    cx.on_next_frame(window, move |this, window, cx| {
                        let current = this.store.inspector_stack.active_entity();
                        let presented = this.workspace_inspector_sheet.as_ref();
                        if !this.workspace_sidebar_open
                            && presented.is_some_and(|(id, _)| *id == route_id)
                            && current.is_some_and(|view| view.entity_id() == route_id)
                        {
                            mounted_focus.focus(window, cx);
                        }
                    });
                    focus
                }
            };
            let view = cx.entity();
            workspace = workspace.child(
                SheetHost::new(cx)
                    .focus_handle(focus)
                    .overlay(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(cx.theme().background.opacity(0.56))
                            .occlude(),
                    )
                    .surface(
                        div().absolute().top_0().bottom_0().right_0().occlude().child(
                            Sheet::new()
                                .size(inspector_width.min(available))
                                .p_0()
                                .gap_0()
                                .child(inspector.take().unwrap()),
                        ),
                    )
                    .request_close(move |window, cx| {
                        view.update(cx, |this, cx| {
                            this.store.inspector_stack.clear(cx);
                            this.focus_workspace_conversation(window, cx);
                        });
                    }),
            );
        }
        workspace
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_core::{AppCommand, ChatId, ChatRecord};
    use lawn_ui::{Root, WindowExt};
    use gpui::{AppContext, ElementId, Entity, Modifiers, TestAppContext, VisualTestContext, size};
    use gpui_base::test_support::{ElementSnapshot, find};
    use tokio::sync::mpsc;

    use crate::app::actions::register_keybindings;
    use crate::prefs::{AudioDevicesState, AudioTestState, Preferences};

    struct WorkspaceFixture {
        view: Entity<GlyphApp>,
        _commands: mpsc::Receiver<AppCommand>,
        _directory: tempfile::TempDir,
    }

    fn workspace(cx: &mut TestAppContext) -> (WorkspaceFixture, &mut VisualTestContext) {
        let directory = tempfile::tempdir().expect("isolated workspace data");
        let db = glyph_core::Store::open(&directory.path().join("glyph.redb")).unwrap();
        db.upsert_chat(&ChatRecord::group(ChatId::random(), "Product team".into(), vec![]))
            .unwrap();
        let (commands, receiver) = mpsc::channel(64);
        cx.update(|cx| {
            lawn_ui::init(cx);
            register_keybindings(cx);
            cx.set_global(Preferences { check_updates_on_startup: false, ..Default::default() });
            cx.set_global(AudioTestState::default());
            cx.set_global(AudioDevicesState { loaded_once: true, ..Default::default() });
            cx.set_global(crate::updater::UpdaterState::default());
        });
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| GlyphApp::new(commands, db, window, cx));
            app = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(1100.), px(720.)));
        render_frame(cx);
        (WorkspaceFixture { view: app.unwrap(), _commands: receiver, _directory: directory }, cx)
    }

    fn render_frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn control(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> ElementSnapshot {
        let id = id.into();
        render_frame(cx);
        cx.update(|window, _| {
            find(window, &[], &id).unwrap_or_else(|| panic!("production workspace control {id:?}"))
        })
    }

    fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
        let target = control(cx, id);
        cx.simulate_click(target.bounds().center(), Modifiers::default());
        render_frame(cx);
    }

    fn composer_id(fixture: &WorkspaceFixture, cx: &mut VisualTestContext) -> ElementId {
        cx.update(|_, cx| {
            let room = fixture.view.read(cx).store.chat_slot.active_entity().unwrap();
            ("glyph-textarea", room.read(cx).composer.entity_id()).into()
        })
    }

    fn draft(fixture: &WorkspaceFixture, cx: &mut VisualTestContext) -> String {
        cx.update(|_, cx| {
            let room = fixture.view.read(cx).store.chat_slot.active_entity().unwrap();
            room.read(cx).composer.read(cx).value().to_string()
        })
    }

    fn close_fixture(fixture: WorkspaceFixture, cx: &mut VisualTestContext) {
        cx.update(|window, _| window.remove_window());
        drop(fixture.view);
        cx.run_until_parked();
        drop(fixture._directory);
    }

    #[gpui::test]
    fn narrow_list_shortcut_and_escape_preserve_the_active_draft(cx: &mut TestAppContext) {
        let (fixture, cx) = workspace(cx);
        let editor = composer_id(&fixture, cx);
        assert_eq!(control(cx, "btn-toggle-sidebar").label(), Some("Скрыть список (Ctrl+B)"));
        click(cx, editor.clone());
        cx.simulate_input("Draft kept while resizing");

        cx.simulate_resize(size(px(720.), px(500.)));
        render_frame(cx);
        assert_eq!(composer_id(&fixture, cx), editor, "resizing retains the chat entity");
        assert_eq!(control(cx, "btn-toggle-sidebar").label(), Some("Показать список (Ctrl+B)"));
        assert_eq!(draft(&fixture, cx), "Draft kept while resizing");

        cx.simulate_keystrokes("ctrl-b");
        render_frame(cx);
        let search = cx.update(|_, cx| {
            let app = fixture.view.read(cx);
            assert!(app.workspace_sidebar_open);
            ("glyph-input", app.store.sidebar.read(cx).search.entity_id())
        });
        assert_eq!(control(cx, search).focused(), Some(true));
        assert!(control(cx, "close-sidebar-overlay").visible());

        cx.simulate_keystrokes("escape");
        render_frame(cx);
        cx.update(|_, cx| assert!(!fixture.view.read(cx).workspace_sidebar_open));
        assert_eq!(control(cx, editor.clone()).focused(), Some(true));
        assert_eq!(draft(&fixture, cx), "Draft kept while resizing");

        click(cx, "navigation-rail-settings");
        cx.update(|_, cx| {
            assert_eq!(fixture.view.read(cx).state().current_page, crate::app::routes::AppPage::Settings)
        });
        cx.simulate_keystrokes("ctrl-f");
        render_frame(cx);
        cx.update(|_, cx| {
            assert_eq!(fixture.view.read(cx).state().current_page, crate::app::routes::AppPage::Chats)
        });
        assert_eq!(control(cx, search).focused(), Some(true));
        cx.simulate_keystrokes("escape");
        assert_eq!(control(cx, editor).focused(), Some(true));
        assert_eq!(draft(&fixture, cx), "Draft kept while resizing");

        cx.simulate_resize(size(px(1100.), px(720.)));
        assert_eq!(control(cx, "btn-toggle-sidebar").label(), Some("Скрыть список (Ctrl+B)"));
        cx.update(|_, cx| assert!(!fixture.view.read(cx).state().sidebar_collapsed));
        close_fixture(fixture, cx);
    }

    #[gpui::test]
    fn narrow_inspector_accepts_keyboard_and_escape_returns_to_composer(cx: &mut TestAppContext) {
        let (fixture, cx) = workspace(cx);
        cx.simulate_resize(size(px(720.), px(500.)));
        let editor = composer_id(&fixture, cx);
        click(cx, "chat-room-header-clickable");
        cx.update(|_, cx| assert!(!fixture.view.read(cx).store.inspector_stack.is_empty()));
        assert!(control(cx, "inspector-close").visible());

        cx.simulate_keystrokes("tab");
        assert_eq!(control(cx, "inspector-close").focused(), Some(true));

        cx.update(|window, cx| {
            window.open_dialog(cx, |dialog, _, _| {
                dialog
                    .title("Inspector details")
                    .child(Button::new("nested-dialog-command").label("Continue"))
            });
        });
        render_frame(cx);
        assert!(control(cx, "nested-dialog-command").visible());
        cx.simulate_keystrokes("escape");
        render_frame(cx);
        cx.update(|window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(!fixture.view.read(cx).store.inspector_stack.is_empty());
        });
        assert_eq!(control(cx, "inspector-close").focused(), Some(true));

        cx.simulate_keystrokes("escape");
        render_frame(cx);
        cx.update(|_, cx| assert!(fixture.view.read(cx).store.inspector_stack.is_empty()));
        assert_eq!(control(cx, editor).focused(), Some(true));
        close_fixture(fixture, cx);
    }
}
