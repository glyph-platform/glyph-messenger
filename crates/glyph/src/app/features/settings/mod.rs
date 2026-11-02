pub mod audio_fields;
pub mod builder;
pub mod ffmpeg_panel;
pub mod page_appearance;
pub mod page_audio;
pub mod page_data;
pub mod page_ffmpeg;
pub mod page_server;
pub mod page_updates;
pub mod relay_table;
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
pub use audio_fields::{CameraPreviewView, MicMeterView};
#[allow(unused_imports)]
pub use builder::settings_ui;

use gpui::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, rems};
use lawn_ui::IconName;
use lawn_ui::button::Button;
use lawn_ui::separator::Separator;
use lawn_ui::{ActiveTheme, StyledExt, h_flex, v_flex};

use crate::app::mvi::Intent;
use crate::app::state::GlyphApp;

impl GlyphApp {
    pub fn open_settings_page(
        &mut self,
        page_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(Intent::OpenSettingsPage(page_ix), window, cx);
    }

    #[allow(dead_code)]
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::OpenSettings, window, cx);
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.dispatch_no_win(Intent::CloseSettings, cx);
    }

    #[allow(dead_code)]
    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(Intent::ToggleSettings, window, cx);
    }

    pub fn render_settings_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let header = h_flex()
            .id("settings-page-header")
            .h(rems(56. / 14.))
            .flex_shrink_0()
            .px_6()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().card_outline)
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
                    .child(Separator::vertical().h_4())
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Настройки"),
                    ),
            )
            .child(
                Button::new("btn-settings-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .accessibility_label("Закрыть настройки")
                    .tooltip("Закрыть (Esc)")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_settings(cx);
                    })),
            );

        let on_select_listener = cx.listener(
            |this: &mut GlyphApp,
             page_ix: &usize,
             window: &mut Window,
             cx: &mut Context<GlyphApp>| {
                this.open_settings_page(*page_ix, window, cx);
            },
        );
        let on_select = move |ix: usize, window: &mut Window, cx: &mut gpui::App| {
            on_select_listener(&ix, window, cx);
        };

        let body = div().id("settings-body").flex_1().min_w_0().min_h_0().overflow_hidden().child(
            self::settings_ui(
                self.store.commands.clone(),
                self.state().settings_selected_page,
                self.state().settings_nav_token,
                on_select,
                cx.listener(|this, _, window, cx| this.dispatch(Intent::OpenClearData, window, cx)),
                cx,
            ),
        );

        let content = v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .text_base()
            .bg(cx.theme().background)
            .child(header)
            .child(body);

        div().flex_1().size_full().min_w_0().min_h_0().child(content)
    }
}
