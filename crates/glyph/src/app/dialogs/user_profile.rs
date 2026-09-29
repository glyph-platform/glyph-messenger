use std::path::PathBuf;

use glyph_core::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::{ActiveTheme, IndexPath, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::{Context, Entity, ParentElement, Styled, Window, div, img, prelude::*, px};

use crate::app::state::GlyphApp;
use crate::app::status::UserStatus;

pub struct ProfileDialogView {
    name_input: Entity<InputState>,
    bio_input: Entity<InputState>,
    status_select: Entity<SelectState<SearchableVec<UserStatus>>>,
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
                    .child(Select::new(&self.status_select).id("profile-status-select").w_full()),
            )
    }
}

impl GlyphApp {
    pub fn open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile.display_name.clone();
        let bio = self.profile.bio.clone();
        let current_status = UserStatus::from_str(&self.profile.status);
        self.profile_name.update(cx, |s, cx| s.set_value(&name, window, cx));
        self.profile_bio.update(cx, |s, cx| s.set_value(&bio, window, cx));
        let selected_idx = UserStatus::ALL.iter().position(|&s| s == current_status).unwrap_or(0);
        let status_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(UserStatus::ALL.to_vec()),
                Some(IndexPath::new(selected_idx)),
                window,
                cx,
            )
        });
        let initial_avatar =
            self.profile.avatar_hash.as_ref().and_then(|h| self.media.get(&h.0).cloned());
        let commands = self.commands.clone();
        let name_input = self.profile_name.clone();
        let bio_input = self.profile_bio.clone();

        let profile_view = cx.new(|_| ProfileDialogView {
            name_input,
            bio_input,
            status_select,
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
                                let status = view
                                    .status_select
                                    .read(cx)
                                    .selected_value()
                                    .copied()
                                    .unwrap_or(UserStatus::Online)
                                    .as_str()
                                    .to_string();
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
