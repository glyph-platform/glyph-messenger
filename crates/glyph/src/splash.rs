//! First window and asynchronous application bootstrap.
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyWindowHandle, App, AppContext, Bounds, Context, FontWeight, Global,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, WindowBounds,
    WindowOptions, div, px, rems, size,
};
use lawn_ui::{ActiveTheme, Root, v_flex};

use crate::prefs::Preferences;

/// Keep networking alive without a parked keeper thread. GPUI must never block
/// while dropping a runtime on application shutdown.
struct NetworkRuntime(Option<tokio::runtime::Runtime>);
impl Global for NetworkRuntime {}
impl Drop for NetworkRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

struct Splash;

impl Render for Splash {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // FigCraft's 960×640 composition, expressed relative to the 14px base
        // font so the brand, type, and gaps scale together with preferences.
        // The library Progress is determinate-only. This segment expresses no
        // percentage and AnimationExt also honors the app's reduced-motion flag.
        let loading = div()
            .debug_selector(|| "splash-track".into())
            .w(rems(160. / 14.))
            .h(rems(3. / 14.))
            .bg(theme.muted)
            .rounded(theme.radius_sm)
            .overflow_hidden()
            .child(
                div()
                    .w(rems(48. / 14.))
                    .h_full()
                    .bg(theme.primary)
                    .rounded(theme.radius_sm)
                    .with_animation(
                        "splash-loading",
                        Animation::new(Duration::from_millis(1400)).repeat().with_max_fps(30.),
                        |el, phase| {
                            el.ml(rems(
                                (112. / 14.) * (1. - (phase * std::f32::consts::TAU).cos()) / 2.,
                            ))
                        },
                    ),
            );

        v_flex()
            .size_full()
            .relative()
            .items_center()
            .justify_center()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                v_flex()
                    .items_center()
                    .child(
                        div()
                            .debug_selector(|| "splash-brand".into())
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(rems(72. / 14.))
                            .rounded(theme.radius_2xl)
                            .bg(theme.primary)
                            .text_color(theme.primary_foreground)
                            .text_size(rems(48. / 14.))
                            .font_weight(FontWeight::BOLD)
                            .child("g"),
                    )
                    .child(
                        div()
                            .mt(rems(24. / 14.))
                            .text_size(rems(36. / 14.))
                            .line_height(rems(44. / 14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Glyph"),
                    )
                    .child(
                        div()
                            .mt(rems(12. / 14.))
                            .text_size(rems(1.))
                            .line_height(rems(20. / 14.))
                            .text_color(theme.muted_foreground)
                            .child("Пространство для общения"),
                    )
                    .child(
                        v_flex()
                            .mt(rems(54. / 14.))
                            .items_center()
                            .gap(rems(16. / 14.))
                            .child(loading)
                            .child(
                                div()
                                    .debug_selector(|| "splash-status".into())
                                    .text_size(rems(12. / 14.))
                                    .line_height(rems(16. / 14.))
                                    .text_color(theme.muted_foreground)
                                    .child("Запускаем Glyph…"),
                            ),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "splash-footer".into())
                    .absolute()
                    .bottom(rems(40. / 14.))
                    .text_size(rems(12. / 14.))
                    .line_height(rems(16. / 14.))
                    .text_color(theme.muted_foreground)
                    .child("Сообщения · Звонки · Файлы"),
            )
    }
}

pub fn start(cx: &mut App) {
    // Only UI prerequisites precede the first window; no disk or network work.
    let bounds = Bounds::centered(None, size(px(960.), px(640.)), cx);
    let splash = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(600.))),
            ..WindowOptions::default()
        },
        |window, cx| {
            window.set_window_title("Glyph");
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            let view = cx.new(|_| Splash);
            // Start after the window has entered its frame lifecycle.
            window.on_next_frame(|window, cx| bootstrap(window.window_handle(), cx));
            cx.new(|cx| Root::new(view, window, cx))
        },
    );
    if let Err(err) = splash {
        tracing::error!("failed to open splash: {err:#}");
        cx.quit();
    }
}

fn bootstrap(splash: AnyWindowHandle, cx: &mut App) {
    let preferences = cx.background_executor().spawn(async { Preferences::load() });
    cx.spawn(async move |cx| {
        let preferences = preferences.await;
        let ticket = preferences.server_ticket.clone();
        cx.update(|cx| {
            Preferences::install(preferences, cx);
            cx.set_global(crate::updater::UpdaterState::default());
            cx.set_global(crate::prefs::AudioTestState::default());
        });

        let startup = cx.background_executor().spawn(async move {
            crate::updater::cleanup_old_update_files();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("glyph-net")
                .build()
                .map_err(|err| glyph_core::CoreError::Other(err.to_string()))?;
            let session =
                runtime.block_on(glyph_core::Session::start_with_server_ticket(None, ticket))?;
            Ok::<_, glyph_core::CoreError>((NetworkRuntime(Some(runtime)), session))
        });
        let result = startup.await;
        cx.update(|cx| {
            match result {
                Ok((runtime, session)) => {
                    crate::updater::init(runtime.0.as_ref().unwrap().handle().clone());
                    cx.set_global(runtime);
                    let main = crate::app::start(cx, session);
                    let _ = main.update(cx, |_, window, _| {
                        window.on_next_frame(move |_, cx| {
                            let _ = splash.update(cx, |_, window, _| window.remove_window());
                        });
                    });
                    return;
                }
                Err(err) => {
                    tracing::error!("failed to start session: {err:#}");
                    if err.is_already_running() && crate::try_activate_existing_window() {
                        cx.quit();
                        return;
                    }
                    crate::show_startup_error(cx, err);
                }
            }
            // Keep the splash until the replacement window exists.
            let _ = splash.update(cx, |_, window, _| window.remove_window());
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn splash_stays_centered_and_readable_across_themes_and_zoom(cx: &mut TestAppContext) {
        cx.update(|cx| {
            lawn_ui::init(cx);
            cx.set_reduce_motion(true);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Splash);
            Root::new(view, window, cx)
        });
        for mode in [lawn_ui::ThemeMode::Light, lawn_ui::ThemeMode::Dark] {
            for font in [12., 14., 22.] {
                for dimensions in [size(px(960.), px(640.)), size(px(480.), px(600.))] {
                    cx.simulate_resize(dimensions);
                    cx.update(|window, cx| {
                        lawn_ui::Theme::change(mode, Some(window), cx);
                        lawn_ui::Theme::global_mut(cx).set_scale(px(font), px(8.));
                        window.draw(cx).clear(cx);
                    });
                    cx.run_until_parked();
                    cx.update(|window, cx| window.draw(cx).clear(cx));
                    let brand = cx.debug_bounds("splash-brand").unwrap();
                    let track = cx.debug_bounds("splash-track").unwrap();
                    let status = cx.debug_bounds("splash-status").unwrap();
                    let footer = cx.debug_bounds("splash-footer").unwrap();
                    assert!((brand.center().x - track.center().x).abs() <= px(1.));
                    assert!((brand.center().x - footer.center().x).abs() <= px(1.));
                    assert!(brand.top() >= px(0.));
                    assert!(track.bottom() < status.top());
                    assert!(
                        status.bottom() < footer.top(),
                        "font={font}, size={dimensions:?}, brand={brand:?}, status={status:?}, footer={footer:?}"
                    );
                    assert!(footer.bottom() <= dimensions.height);
                    assert!(footer.left() >= px(0.));
                    assert!(footer.right() <= dimensions.width);
                }
            }
        }
        cx.update(|window, _| window.remove_window());
    }

    #[tokio::test]
    async fn runtime_owner_can_be_dropped_from_an_async_context() {
        // Runtime::drop would panic here; application teardown must not block.
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        drop(NetworkRuntime(Some(runtime)));
    }
}
