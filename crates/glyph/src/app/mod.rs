pub mod actions;
pub mod components;
pub mod dialogs;
pub mod pages;
pub mod state;
pub mod status;

pub use actions::*;
pub use pages::*;
pub use state::*;
#[allow(unused_imports)]
pub use status::*;

use std::rc::Rc;

use glyph_core::Session;
use gpui_kit::base::ResizeHandleRenderer;
use gpui_kit::component::{
    ActiveTheme, Root, TitleBar, WindowExt, h_resizable, resizable_panel, v_flex,
};
use gpui_kit::{
    AnyWindowHandle, App, Bounds, ClipboardItem, Context, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, WindowBounds, WindowOptions, div, prelude::*, px,
};
use tray_item::{IconSource, TrayItem};

pub fn hide_window(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                let hwnd = win32.hwnd.get() as windows_sys::Win32::Foundation::HWND;
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                        hwnd,
                        windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE,
                    );
                }
                return;
            }
        }
    }

    window.minimize_window();
}

pub fn restore_window(window: &mut Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window) {
            if let RawWindowHandle::Win32(win32) = handle.as_raw() {
                let hwnd = win32.hwnd.get() as windows_sys::Win32::Foundation::HWND;
                unsafe {
                    if windows_sys::Win32::UI::WindowsAndMessaging::IsIconic(hwnd) != 0 {
                        windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                            hwnd,
                            windows_sys::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                        );
                    } else {
                        windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                            hwnd,
                            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW,
                        );
                    }
                    windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
                }
            }
        }
    }

    window.activate_window();
}

pub fn start(cx: &mut App, session: Session) {
    register_keybindings(cx);

    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayAction>();
    #[cfg(target_os = "windows")]
    let icon_source = {
        use windows_sys::Win32::UI::WindowsAndMessaging::{LoadIconW, IDI_APPLICATION};
        let hicon = unsafe { LoadIconW(0, IDI_APPLICATION) };
        IconSource::RawIcon(hicon)
    };
    #[cfg(not(target_os = "windows"))]
    let icon_source = IconSource::Resource("applications-internet");

    let tray_res = TrayItem::new("Glyph", icon_source);
    let mut tray = tray_res.ok();
    if let Some(t) = tray.as_mut() {
        let _ = t.add_label("Glyph");
        let tx_show = tray_tx.clone();
        let _ = t.add_menu_item("Открыть Glyph", move || {
            let _ = tx_show.try_send(TrayAction::Show);
        });
        let tx_quit = tray_tx.clone();
        let _ = t.add_menu_item("Выход", move || {
            let _ = tx_quit.try_send(TrayAction::Quit);
        });
    }

    let bounds = Bounds::centered(None, gpui_kit::size(px(1100.), px(720.)), cx);
    let events = session.events.clone();
    let commands = session.commands();
    let window_handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(gpui_kit::size(px(720.), px(500.))),
                ..TitleBar::window_options()
            },
            |window, cx| {
                let has_tray = tray.is_some();
                window.on_window_should_close(cx, move |window, _| {
                    if has_tray {
                        hide_window(window);
                    } else {
                        window.minimize_window();
                    }
                    false
                });
                let view = cx.new(|cx| {
                    crate::prefs::Preferences::global(cx).clone().apply(Some(window), cx);
                    let mut app = GlyphApp::new(commands, window, cx);
                    app.subscribe_events(events, cx);
                    app._tray = tray;
                    if crate::prefs::Preferences::global(cx).check_updates_on_startup {
                        crate::updater::trigger_check(window, cx);
                    }
                    window.activate_window();
                    app
                });
                cx.new(|cx| Root::new(view, window, cx))
            },
        )
        .unwrap();

    let any_window: AnyWindowHandle = window_handle.into();
    cx.spawn(async move |cx| {
        while let Ok(action) = tray_rx.recv().await {
            match action {
                TrayAction::Show => {
                    cx.update(|cx| {
                        let _ = any_window.update(cx, |_view, window, _| {
                            restore_window(window);
                        });
                        cx.activate(true);
                    });
                }
                TrayAction::Quit => {
                    cx.update(|cx| {
                        cx.quit();
                    });
                }
            }
        }
    })
    .detach();

    cx.activate(true);
}

impl GlyphApp {
    fn render_main_layout(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (sidebar_side, is_card, shadow) = {
            let prefs = crate::prefs::Preferences::global(cx);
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

impl Render for GlyphApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(
                cx.listener(|this, _: &NewContact, window, cx| this.open_add_contact(window, cx)),
            )
            .on_action(cx.listener(|this, _: &CopyTicket, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(this.ticket.clone()));
                window.push_notification("Пригласительный билет скопирован", cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenProfile, window, cx| this.open_profile(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.toggle_settings(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &CloseSettings, _, cx| {
                    if this.current_page == AppPage::FfmpegFilters {
                        this.close_ffmpeg_filters(cx);
                    } else {
                        this.close_settings(cx);
                    }
                }),
            )
            .on_action(
                cx.listener(|this, _: &OpenFfmpegFilters, window, cx| {
                    this.open_ffmpeg_filters(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &CloseFfmpegFilters, _, cx| {
                    this.close_ffmpeg_filters(cx);
                }),
            )
            .on_action(cx.listener(|this, _: &AttachFile, _, cx| this.pick_media(cx)))
            .on_action(cx.listener(|this, _: &StartCall, _, cx| this.start_call(false, cx)))
            .on_action(
                cx.listener(|this, _: &NewGroup, window, cx| this.open_new_group(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FocusSearch, window, cx| this.focus_search(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)),
            )
            .on_action(
                cx.listener(|this, _: &NavigateBack, window, cx| this.navigate_back(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &NavigateForward, window, cx| {
                    this.navigate_forward(window, cx)
                }),
            )
            .child(self.render_title_bar(window, cx))
            .child(match self.current_page {
                AppPage::Chats => self.render_main_layout(window, cx).into_any_element(),
                AppPage::Settings => self.render_settings_page(window, cx).into_any_element(),
                AppPage::FfmpegFilters => self.render_ffmpeg_filters_page(window, cx).into_any_element(),
            })
            .child(self.render_call_indicator(cx))
            .children(Root::render_sheet_layer(window, cx))
            .children(Root::render_dialog_layer(window, cx))
            .children(Root::render_notification_layer(window, cx))
    }
}
