use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::Button;
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, img,
    prelude::*, px,
};

use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the central Media & Files Vault gallery.
    pub fn render_vault_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_media = self.media.len();
        let data_dir = self.data_dir.clone();

        let header = h_flex()
            .id("vault-page-header")
            .h(px(52.))
            .px_6()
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
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Медиатека и файлы"),
                    )
                    .child(Badge::new().count(total_media)),
            )
            .child(
                Button::new("btn-open-storage-folder")
                    .outline()
                    .small()
                    .icon(IconName::Folder)
                    .label("Открыть папку хранилища")
                    .on_click(cx.listener(move |_, _, _, _| {
                        let _ = open::that(&data_dir);
                    })),
            );

        let content = if self.media.is_empty() {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(
                                    Icon::new(IconName::Folder)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .title(EmptyTitle::new().child("Медиатека пуста"))
                        .description(EmptyDescription::new().child(
                            "Отправляйте или получайте фотографии и файлы в беседах — они появятся здесь.",
                        )),
                )
                .into_any_element()
        } else {
            let mut grid = div()
                .id("vault-grid-scroll")
                .flex()
                .flex_wrap()
                .gap_3()
                .p_6()
                .overflow_y_scroll();

            for (i, (_hash, path)) in self.media.iter().enumerate() {
                let file_name = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Файл".to_string());

                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                let is_image = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
                let path_clone = path.clone();

                let card = if is_image {
                    v_flex()
                        .id(format!("vault-item-img-{}", i))
                        .w(px(140.))
                        .h(px(160.))
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().tokens.sidebar)
                        .overflow_hidden()
                        .cursor_pointer()
                        .hover(|this| this.border_color(cx.theme().primary))
                        .on_click(cx.listener(move |_, _, _, _| {
                            let _ = open::that(&path_clone);
                        }))
                        .child(
                            div()
                                .w_full()
                                .h(px(110.))
                                .bg(cx.theme().muted.opacity(0.3))
                                .overflow_hidden()
                                .child(img(path.clone()).size_full()),
                        )
                        .child(
                            v_flex()
                                .p_2()
                                .justify_center()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .truncate()
                                        .text_color(cx.theme().foreground)
                                        .child(file_name),
                                ),
                        )
                } else {
                    v_flex()
                        .id(format!("vault-item-file-{}", i))
                        .w(px(140.))
                        .h(px(160.))
                        .p_3()
                        .rounded(cx.theme().radius)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().tokens.sidebar)
                        .justify_between()
                        .cursor_pointer()
                        .hover(|this| this.border_color(cx.theme().primary))
                        .on_click(cx.listener(move |_, _, _, _| {
                            let _ = open::that(&path_clone);
                        }))
                        .child(
                            div()
                                .size(px(40.))
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().primary.opacity(0.1))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::FileText)
                                        .text_color(cx.theme().primary),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_medium()
                                        .truncate()
                                        .text_color(cx.theme().foreground)
                                        .child(file_name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(ext.to_uppercase()),
                                ),
                        )
                };

                grid = grid.child(card);
            }

            grid.into_any_element()
        };

        v_flex()
            .id("vault-page-container")
            .size_full()
            .bg(cx.theme().background)
            .child(header)
            .child(div().flex_1().overflow_hidden().child(content))
            .into_any_element()
    }
}
