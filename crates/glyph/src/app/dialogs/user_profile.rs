use std::path::PathBuf;

use glyph_core::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, Entity, ParentElement, Styled, Window, div, img, prelude::*, px};

use crate::app::state::GlyphApp;
use crate::app::status::UserStatus;

pub struct ProfileDialogView {
    name_input: Entity<InputState>,
    bio_input: Entity<InputState>,
    selected_status: UserStatus,
    initial_avatar: Option<PathBuf>,
    pending_avatar: Option<PathBuf>,
}

impl Render for ProfileDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_avatar = self.pending_avatar.as_ref().or(self.initial_avatar.as_ref());
        let name_value = self.name_input.read(cx).value().to_string();

        v_flex()
            .gap_3()
            .child(
                Field::new().label("Аватар").child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(if let Some(path) = active_avatar {
                            div()
                                .size(px(48.))
                                .rounded_full()
                                .overflow_hidden()
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(img(path.clone()).size_full())
                                .into_any_element()
                        } else {
                            div()
                                .size(px(48.))
                                .child(Avatar::new().name(name_value).size(px(48.)))
                                .into_any_element()
                        })
                        .child(
                            Button::new("profile-avatar")
                                .outline()
                                .small()
                                .icon(IconName::Image)
                                .label(if active_avatar.is_some() {
                                    "Сменить изображение…"
                                } else {
                                    "Выбрать изображение…"
                                })
                                .on_click(cx.listener(|_this, _, _, cx| {
                                    cx.spawn(async move |this, cx| {
                                        let path = cx
                                            .background_spawn(async {
                                                rfd::FileDialog::new()
                                                    .add_filter(
                                                        "image",
                                                        &["png", "jpg", "jpeg", "webp", "gif"],
                                                    )
                                                    .pick_file()
                                            })
                                            .await;
                                        if let Some(path) = path {
                                            let _ = this.update(cx, |this, cx| {
                                                this.pending_avatar = Some(path);
                                                cx.notify();
                                            });
                                        }
                                    })
                                    .detach();
                                })),
                        ),
                ),
            )
            .child(
                Field::new()
                    .label("Имя пользователя")
                    .child(Input::new(&self.name_input).cleanable(true)),
            )
            .child(
                Field::new()
                    .label("О себе")
                    .description("Краткая информация")
                    .child(Input::new(&self.bio_input).cleanable(true)),
            )
            .child(
                Field::new()
                    .label("Статус")
                    .description("Выберите текущий статус в сети")
                    .child({
                        let selected = self.selected_status;
                        h_flex()
                            .w_full()
                            .gap_2()
                            .children(UserStatus::ALL.into_iter().map(|status| {
                                let is_selected = selected == status;
                                let status_color = status.color(cx);
                                h_flex()
                                    .id(format!("status-opt-{}", status.as_str()))
                                    .flex_1()
                                    .h(px(36.))
                                    .items_center()
                                    .justify_center()
                                    .gap_2()
                                    .px_2()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(if is_selected {
                                        cx.theme().primary
                                    } else {
                                        cx.theme().border
                                    })
                                    .bg(if is_selected {
                                        cx.theme().secondary
                                    } else {
                                        cx.theme().background
                                    })
                                    .hover(|s| {
                                        if !is_selected {
                                            s.bg(cx.theme().muted.opacity(0.4))
                                        } else {
                                            s
                                        }
                                    })
                                    .cursor_pointer()
                                    .child(div().size(px(8.)).rounded_full().bg(status_color))
                                    .child(
                                        div()
                                            .text_xs()
                                            .when(is_selected, |s| {
                                                s.font_medium().text_color(cx.theme().foreground)
                                            })
                                            .when(!is_selected, |s| {
                                                s.text_color(cx.theme().muted_foreground)
                                            })
                                            .child(status.as_str()),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_status = status;
                                        cx.notify();
                                    }))
                            }))
                    }),
            )
    }
}

impl GlyphApp {
    pub fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile.display_name.clone();
        let bio = self.profile.bio.clone();
        let current_status = UserStatus::from_str(&self.profile.status);
        self.store.profile_name.update(cx, |s, cx| s.set_value(&name, window, cx));
        self.store.profile_bio.update(cx, |s, cx| s.set_value(&bio, window, cx));
        let initial_avatar =
            self.profile.avatar_hash.as_ref().and_then(|h| self.media.get(&h.0).cloned());
        let commands = self.store.commands.clone();
        let name_input = self.store.profile_name.clone();
        let bio_input = self.store.profile_bio.clone();

        let profile_view = cx.new(|_| ProfileDialogView {
            name_input,
            bio_input,
            selected_status: current_status,
            initial_avatar,
            pending_avatar: None,
        });

        window.open_dialog(cx, move |dialog, _, _| {
            let profile_view = profile_view.clone();
            let commands = commands.clone();

            dialog
                .child(
                    DialogHeader::new().child(DialogTitle::new().child("Ваш профиль")).child(
                        DialogDescription::new().child(
                            "Настройте имя пользователя, информацию о себе и сетевой статус.",
                        ),
                    ),
                )
                .child(profile_view.clone())
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("profile-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("profile-save").primary().label("Сохранить").on_click(
                            move |_, window, cx| {
                                let view = profile_view.read(cx);
                                let status = view.selected_status.as_str().to_string();
                                let avatar_path = view.pending_avatar.clone();
                                let display_name = view.name_input.read(cx).value().to_string();
                                let bio = view.bio_input.read(cx).value().to_string();
                                let _ = commands.try_send(AppCommand::UpdateProfile {
                                    display_name,
                                    bio,
                                    status,
                                    avatar_path,
                                });
                                window.close_dialog(cx);
                            },
                        )),
                )
        });
    }
}
