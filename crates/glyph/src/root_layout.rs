use gpui::{
    AnyView, App, Bounds, Context, Entity, Render, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use gpui_transit::{NavRoute, SlotNavigator};
use lawn_ui::{ActiveTheme, Root, TitleBar, v_flex};

use crate::app::GlyphApp;
use crate::prefs::Preferences;
use crate::splash::SplashScreen;

#[derive(Clone, Debug, Eq, PartialEq, Hash, NavRoute)]
enum RootRoute {
    Guest,
    Home,
}

enum Layout {
    Guest(AnyView),
    Home(Entity<GlyphApp>),
}

impl Render for Layout {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        match self {
            Self::Guest(screen) => screen.clone().into_any_element(),
            Self::Home(home) => home.clone().into_any_element(),
        }
    }
}

pub struct RootLayout {
    slot: SlotNavigator<RootRoute, Layout>,
}

impl RootLayout {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let mut slot = SlotNavigator::new(0);
        slot.activate_simple(RootRoute::Guest, cx, |_, cx| {
            Layout::Guest(cx.new(|_| SplashScreen).into())
        });
        Self { slot }
    }

    pub fn enter_home(&mut self, home: Entity<GlyphApp>, cx: &mut Context<Self>) {
        cx.observe(&home, |_, _, cx| cx.notify()).detach();
        self.slot.activate_simple(RootRoute::Home, cx, |_, _| Layout::Home(home));
    }

    pub fn show_error(&mut self, err: glyph_core::CoreError, cx: &mut Context<Self>) {
        let error = cx.new(|_| crate::StartupErrorView {
            err: err.to_string(),
            is_already_running: err.is_already_running(),
        });
        let guest = self.slot.active_entity().expect("guest layout is active during startup");
        guest.update(cx, |layout, cx| {
            *layout = Layout::Guest(error.into());
            cx.notify();
        });
    }

    pub(crate) fn home(&self, cx: &App) -> Option<Entity<GlyphApp>> {
        match self.slot.active_entity()?.read(cx) {
            Layout::Home(home) => Some(home.clone()),
            Layout::Guest(_) => None,
        }
    }

    pub(crate) fn close(&self, window: &mut Window, cx: &mut App) -> bool {
        let Some(home) = self.home(cx) else {
            cx.quit();
            return true;
        };
        if home.read(cx).has_tray() {
            crate::app::hide_window(window);
        } else {
            window.minimize_window();
        }
        false
    }
}

impl Render for RootLayout {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(self.render_title_bar(window, cx))
            .child(div().flex_1().min_h_0().w_full().child(self.slot.render()))
    }
}

pub fn start(cx: &mut App) {
    cx.set_global(Preferences::default());
    let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
    let result = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(720.), px(500.))),
            ..TitleBar::window_options()
        },
        |window, cx| {
            window.set_window_title("Glyph");
            let layout = cx.new(RootLayout::new);
            let close_layout = layout.clone();
            window.on_window_should_close(cx, move |window, cx| {
                close_layout.update(cx, |layout, cx| layout.close(window, cx))
            });
            let startup_layout = layout.clone();
            window.on_next_frame(move |window, cx| {
                crate::splash::bootstrap(startup_layout, window.window_handle(), cx)
            });
            cx.new(|cx| Root::new(layout, window, cx))
        },
    );
    if let Err(err) = result {
        tracing::error!("failed to open Glyph: {err:#}");
        cx.quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn startup_failure_replaces_splash_in_the_guest_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            lawn_ui::init(cx);
            cx.set_global(Preferences::default());
            cx.set_reduce_motion(true);
        });
        let mut layout = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(RootLayout::new);
            layout = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("splash-brand").is_some());
        cx.update(|window, cx| {
            layout.unwrap().update(cx, |layout, cx| {
                layout.show_error(glyph_core::CoreError::Other("startup test".into()), cx);
            });
            window.draw(cx).clear(cx);
            assert!(
                gpui_base::test_support::find(window, &[], &"btn-close-error".into()).is_some()
            );
        });
        assert!(cx.debug_bounds("app-title-bar").is_some());
        assert!(cx.debug_bounds("splash-brand").is_none());
    }
}
