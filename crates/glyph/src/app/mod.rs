pub mod actions;
pub mod dialogs;
pub mod features;
pub mod mvi;
pub mod routes;
pub mod shell;
pub mod state;
pub mod status;

#[allow(unused_imports)]
pub use actions::*;
#[allow(unused_imports)]
pub use features::*;
pub use mvi::*;
pub use routes::*;
#[allow(unused_imports)]
pub use shell::*;
pub use state::*;
#[allow(unused_imports)]
pub use status::*;

use glyph_core::Session;
use gpui::{
    AnyWindowHandle, App, Bounds, Context, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Window, WindowBounds, WindowOptions, div, prelude::*, px,
};
use lawn_ui::{ActiveTheme, Root, TitleBar, WindowExt, v_flex};
use tray_item::{IconSource, TrayItem};

pub fn hide_window(window: &Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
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

    window.minimize_window();
}

pub fn restore_window(window: &mut Window) {
    #[cfg(target_os = "windows")]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win32) = handle.as_raw()
        {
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

    window.activate_window();
}

pub fn start(cx: &mut App, session: Session) -> AnyWindowHandle {
    register_keybindings(cx);

    let (tray_tx, tray_rx) = async_channel::unbounded::<TrayAction>();
    #[cfg(target_os = "windows")]
    let icon_source = {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};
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

    let bounds = Bounds::centered(None, gpui::size(px(1100.), px(720.)), cx);
    let events = session.events.clone();
    let video_frames = session.video_frames.clone();
    let commands = session.commands();
    cx.set_global(crate::app::actions::SessionCommands(commands.clone()));
    let tray_commands = commands.clone();
    let window_handle = cx
        .open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(gpui::size(px(720.), px(500.))),
                ..TitleBar::window_options()
            },
            |window, cx| {
                window.set_window_title("Glyph");
                let has_tray = tray.is_some();
                window.on_window_should_close(cx, move |window, _| {
                    if has_tray {
                        hide_window(window);
                    } else {
                        window.minimize_window();
                    }
                    false
                });
                let queries = session.queries();
                let view = cx.new(|cx| {
                    crate::prefs::Preferences::global(cx).clone().apply(Some(window), cx);
                    let mut app = GlyphApp::new(commands, queries, window, cx);
                    app.subscribe_events(events, cx);
                    app.subscribe_video_frames(video_frames, cx);
                    app.set_tray(tray);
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
                    let _ = tray_commands.send(glyph_core::AppCommand::Shutdown).await;
                    cx.update(|cx| {
                        cx.quit();
                    });
                }
            }
        }
    })
    .detach();

    cx.activate(true);
    any_window
}

impl Render for GlyphApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &NewContact, window, cx| {
                this.dispatch(Intent::OpenAddContact, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyTicket, window, cx| {
                this.dispatch(Intent::CopyTicket, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenProfile, window, cx| {
                this.dispatch(Intent::OpenProfile, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.dispatch(Intent::ToggleSettings, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissOverlay, window, cx| {
                if this.store.overlay.is_presented() {
                    this.store.overlay.dismiss_top_and_restore_focus(window, cx);
                    return;
                }
                if lawn_ui::base::active_focus_trap(window, cx).is_some() {
                    window.dispatch_action(Box::new(lawn_ui::base::actions::Cancel), cx);
                    return;
                }
                if window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                    || window.has_focused_input(cx)
                {
                    cx.propagate();
                    return;
                }
                if !this.store.inspector_stack.is_empty() {
                    this.store.inspector_stack.clear(cx);
                    return;
                }
                if this.state().current_page != AppPage::Chats {
                    this.dispatch(Intent::SwitchPage(AppPage::Chats), window, cx);
                    return;
                }
                this.dispatch(Intent::CloseActiveOverlayOrPage, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                if this.store.overlay.is_presented() {
                    this.store.overlay.dismiss_top_and_restore_focus(window, cx);
                    return;
                }
                if lawn_ui::base::active_focus_trap(window, cx).is_some() {
                    window.dispatch_action(Box::new(lawn_ui::base::actions::Cancel), cx);
                    return;
                }
                if window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                    || window.has_focused_input(cx)
                {
                    cx.propagate();
                    return;
                }
                if !this.store.inspector_stack.is_empty() {
                    this.store.inspector_stack.clear(cx);
                    return;
                }
                if this.state().current_page != AppPage::Chats {
                    this.dispatch(Intent::SwitchPage(AppPage::Chats), window, cx);
                    return;
                }
                this.dispatch(Intent::CloseActiveOverlayOrPage, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFfmpegFilters, window, cx| {
                this.dispatch(Intent::OpenFfmpegFilters, window, cx);
            }))
            .on_action(cx.listener(|this, _: &AttachFile, window, cx| {
                this.dispatch(Intent::PickMedia, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StartCall, window, cx| {
                this.dispatch(Intent::StartCall { video: false }, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewGroup, window, cx| {
                this.dispatch(Intent::OpenNewGroup, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindInConversation, window, cx| {
                if this.state().current_page == AppPage::Chats
                    && let Some(room) = this.store.chat_slot.active_entity()
                {
                    room.update(cx, |room, cx| room.open_message_search(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.focus_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.toggle_workspace_sidebar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavigateBack, window, cx| {
                this.dispatch(Intent::NavigateBack, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NavigateForward, window, cx| {
                this.dispatch(Intent::NavigateForward, window, cx);
            }))
            .child(self.render_title_bar(window, cx))
            .child(
                lawn_ui::h_flex()
                    .size_full()
                    .flex_1()
                    .overflow_hidden()
                    .child(self.render_navigation_rail(window, cx))
                    .child(div().size_full().flex_1().overflow_hidden().child(
                        match self.state().current_page {
                            AppPage::Chats => {
                                self.render_main_layout(window, cx).into_any_element()
                            }
                            AppPage::Network => self.render_network_page(window, cx),
                            AppPage::Vault => self.render_vault_page(window, cx),
                            AppPage::Calls => self.render_calls_page(window, cx),
                            AppPage::Settings => {
                                self.render_settings_page(window, cx).into_any_element()
                            }
                        },
                    )),
            )
            .child(self.render_call_indicator(cx))
            .child(self.render_shared_media_indicator(cx))
            .children(self.store.overlay.render_overlay(Some(cx.listener(|this, _, _, cx| {
                this.store.overlay.dismiss_top(cx);
            }))))
    }
}
