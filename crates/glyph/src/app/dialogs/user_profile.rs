use glyph_core::AppCommand;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::Input;
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::{IndexPath, WindowExt, v_flex};
use gpui_kit::{Context, ParentElement, Styled, Window, prelude::*};

use crate::app::state::GlyphApp;
use crate::app::status::UserStatus;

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
        let name_in = self.profile_name.clone();
        let bio_in = self.profile_bio.clone();
        let status_select_in = status_select.clone();
        let commands = self.commands.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let name_in = name_in.clone();
            let bio_in = bio_in.clone();
            let status_select_in = status_select_in.clone();
            let commands = commands.clone();
            dialog
                .child(
                    DialogHeader::new().child(DialogTitle::new().child("Ваш профиль")).child(
                        DialogDescription::new().child(
                            "Настройте имя пользователя, информацию о себе и сетевой статус.",
                        ),
                    ),
                )
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            Field::new()
                                .label("Имя пользователя")
                                .child(Input::new(&name_in).cleanable(true)),
                        )
                        .child(
                            Field::new()
                                .label("О себе")
                                .description("Краткая информация")
                                .child(Input::new(&bio_in).cleanable(true)),
                        )
                        .child(
                            Field::new()
                                .label("Статус")
                                .description("Выберите текущий статус в сети")
                                .child(
                                    Select::new(&status_select_in)
                                        .id("profile-status-select")
                                        .w_full(),
                                ),
                        )
                        .child(
                            Field::new().label("Аватар").child(
                                Button::new("profile-avatar")
                                    .outline()
                                    .icon(IconName::Image)
                                    .label("Выбрать изображение…")
                                    .on_click({
                                        let commands = commands.clone();
                                        let name_in = name_in.clone();
                                        let bio_in = bio_in.clone();
                                        let status_select_in = status_select_in.clone();
                                        move |_, window, cx| {
                                            let commands = commands.clone();
                                            let name = name_in.read(cx).value().to_string();
                                            let bio = bio_in.read(cx).value().to_string();
                                            let status = status_select_in
                                                .read(cx)
                                                .selected_value()
                                                .copied()
                                                .unwrap_or(UserStatus::Online)
                                                .as_str()
                                                .to_string();
                                            window.close_dialog(cx);
                                            cx.spawn(async move |cx| {
                                                let path = cx
                                                    .background_spawn(async {
                                                        rfd::FileDialog::new()
                                                            .add_filter(
                                                                "image",
                                                                &[
                                                                    "png", "jpg", "jpeg", "webp",
                                                                    "gif",
                                                                ],
                                                            )
                                                            .pick_file()
                                                    })
                                                    .await;
                                                if let Some(path) = path {
                                                    let _ = commands.try_send(
                                                        AppCommand::UpdateProfile {
                                                            display_name: name,
                                                            bio,
                                                            status,
                                                            avatar_path: Some(path),
                                                        },
                                                    );
                                                }
                                            })
                                            .detach();
                                        }
                                    }),
                            ),
                        ),
                )
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("profile-cancel")
                                .outline()
                                .label("Отмена")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("profile-save").primary().label("Сохранить").on_click(
                            {
                                let name_in = name_in.clone();
                                let bio_in = bio_in.clone();
                                let status_select_in = status_select_in.clone();
                                let commands = commands.clone();
                                move |_, window, cx| {
                                    let status = status_select_in
                                        .read(cx)
                                        .selected_value()
                                        .copied()
                                        .unwrap_or(UserStatus::Online)
                                        .as_str()
                                        .to_string();
                                    let _ = commands.try_send(AppCommand::UpdateProfile {
                                        display_name: name_in.read(cx).value().to_string(),
                                        bio: bio_in.read(cx).value().to_string(),
                                        status,
                                        avatar_path: None,
                                    });
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
    }
}
