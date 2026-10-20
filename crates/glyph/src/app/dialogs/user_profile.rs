use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui_kit::component::form::Field;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, IntoElement, ParentElement, Render, Styled,
    Window, div, img, prelude::*, px,
};
use gpui_transit::NavFocusable;

use super::host::DialogOutput;
use super::modal_card::modal_card;
use crate::app::status::UserStatus;

pub struct UserProfileModal {
    pub name_input: Entity<InputState>,
    pub bio_input: Entity<InputState>,
    pub selected_status: UserStatus,
    pub initial_avatar: Option<PathBuf>,
    pub pending_avatar: Option<PathBuf>,
    pub focus_handle: FocusHandle,
}

impl UserProfileModal {
    pub fn new(
        display_name: &str,
        bio: &str,
        status: UserStatus,
        avatar: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Ваше имя");
            s.set_value(display_name, window, cx);
            s
        });
        let bio_input = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("О себе");
            s.set_value(bio, window, cx);
            s
        });

        Self {
            name_input,
            bio_input,
            selected_status: status,
            initial_avatar: avatar,
            pending_avatar: None,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl EventEmitter<DialogOutput> for UserProfileModal {}

impl NavFocusable for UserProfileModal {
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        Some(self.focus_handle.clone())
    }
}

impl Render for UserProfileModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_avatar = self.pending_avatar.as_ref().or(self.initial_avatar.as_ref());
        let name_value = self.name_input.read(cx).value().to_string();

        modal_card(cx)
            .child(
                DialogHeader::new().child(DialogTitle::new().child("Ваш профиль")).child(
                    DialogDescription::new()
                        .child("Настройте имя пользователя, информацию о себе и сетевой статус."),
                ),
            )
            .child(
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
                                                                &[
                                                                    "png", "jpg", "jpeg", "webp",
                                                                    "gif",
                                                                ],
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
                                h_flex().w_full().gap_2().children(UserStatus::ALL.into_iter().map(
                                    |status| {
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
                                            .child(
                                                div().size(px(8.)).rounded_full().bg(status_color),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .when(is_selected, |s| {
                                                        s.font_medium()
                                                            .text_color(cx.theme().foreground)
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
                                    },
                                ))
                            }),
                    ),
            )
            .child(
                DialogFooter::new()
                    .child(Button::new("profile-cancel").outline().label("Отмена").on_click(
                        cx.listener(|_this, _, _, cx| {
                            cx.emit(DialogOutput::Close);
                        }),
                    ))
                    .child(Button::new("profile-save").primary().label("Сохранить").on_click(
                        cx.listener(|this, _, _, cx| {
                            let status = this.selected_status.as_str().to_string();
                            let avatar_path = this.pending_avatar.clone();
                            let display_name = this.name_input.read(cx).value().to_string();
                            let bio = this.bio_input.read(cx).value().to_string();
                            cx.emit(DialogOutput::UpdateProfile {
                                display_name,
                                bio,
                                status,
                                avatar_path,
                            });
                        }),
                    )),
            )
    }
}
