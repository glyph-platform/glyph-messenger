pub mod audio_fields;
pub mod builder;
pub mod ffmpeg_panel;
pub mod updater_field;

#[allow(dead_code)]
pub const PAGE_APPEARANCE: usize = 0;
#[allow(dead_code)]
pub const PAGE_AUDIO: usize = 1;
#[allow(dead_code)]
pub const PAGE_FFMPEG: usize = 2;
#[allow(dead_code)]
pub const PAGE_SERVER: usize = 3;
#[allow(dead_code)]
pub const PAGE_DATA: usize = 4;
#[allow(dead_code)]
pub const PAGE_UPDATES: usize = 5;

#[allow(unused_imports)]
pub use audio_fields::MicMeterView;
#[allow(unused_imports)]
pub use builder::settings_ui;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};

use crate::app::pages::AppPage;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_settings_page(
        &mut self,
        page_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::prefs::ensure_audio_devices_loaded(window, cx);
        if page_ix != PAGE_AUDIO {
            crate::prefs::stop_all_audio_tests(cx);
        }
        self.settings_selected_page = page_ix;
        self.settings_nav_token = self.settings_nav_token.wrapping_add(1);
        self.current_page = AppPage::Settings;
        cx.notify();
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_page(PAGE_APPEARANCE, window, cx);
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        if self.current_page == AppPage::Settings {
            crate::prefs::stop_all_audio_tests(cx);
            self.current_page = AppPage::Chats;
            cx.notify();
        }
    }

    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current_page == AppPage::Settings {
            self.close_settings(cx);
        } else {
            self.open_settings(window, cx);
        }
    }

    pub fn render_settings_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (is_card, shadow) = {
            let prefs = crate::prefs::Preferences::global(cx);
            (prefs.layout_style.is_card(), prefs.shadow)
        };

        let header = h_flex()
            .id("settings-page-header")
            .h(px(46.))
            .px_4()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("btn-settings-back")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .label("К чатам")
                            .tooltip("Вернуться к чатам (Esc)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_settings(cx);
                            })),
                    )
                    .child(
                        div()
                            .h(px(16.))
                            .w(px(1.))
                            .bg(cx.theme().border),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Настройки"),
                    ),
            )
            .child(
                Button::new("btn-settings-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Закрыть (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_settings(cx);
                    })),
            );

        let body = div()
            .id("settings-body")
            .size_full()
            .flex_1()
            .overflow_hidden()
            .child(self::settings_ui(
                self.commands.clone(),
                self.settings_selected_page,
                self.settings_nav_token,
                cx,
            ));

        let content = v_flex()
            .size_full()
            .flex_1()
            .bg(cx.theme().background)
            .child(header)
            .child(body);

        let outer = div().flex_1().size_full();
        if is_card {
            outer.px_2().pb_2().child(
                div()
                    .id("settings-page-card")
                    .size_full()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .overflow_hidden()
                    .when(shadow, |this| this.shadow_sm())
                    .child(content),
            )
        } else {
            outer.child(content)
        }
    }
}
