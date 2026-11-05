mod details;
pub(crate) use details::save_file;
mod model;
use crate::app::state::GlyphApp;
use gpui::AppContext;
use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div, uniform_list,
};
use lawn_ui::StyledExt;
use lawn_ui::empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle};
use lawn_ui::input::{Input, InputState};
use lawn_ui::{ActiveTheme, Button, Icon, IconName, WindowExt, h_flex, v_flex};
use lawn_ui::{TabsList, TabsTrigger};
use model::{FileEntry, FileKind};
use std::{collections::HashMap, path::PathBuf};

/// Owns query, filter and derived rows across section changes. No filesystem I/O in render.
pub(crate) struct VaultFeature {
    search: Entity<InputState>,
    kind: FileKind,
    source: HashMap<[u8; 32], PathBuf>,
    files: Vec<FileEntry>,
    visible: Vec<usize>,
    directory: PathBuf,
    metadata: HashMap<[u8; 32], (String, String, u64)>,
    _subscriptions: Vec<Subscription>,
}
impl VaultFeature {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск по имени файла…"));
        let subscription = cx.observe(&search, |this, _, cx| this.refilter(cx));
        Self {
            metadata: HashMap::new(),
            search,
            kind: FileKind::All,
            source: HashMap::new(),
            files: Vec::new(),
            visible: Vec::new(),
            directory: PathBuf::new(),
            _subscriptions: vec![subscription],
        }
    }
    pub(crate) fn sync(
        &mut self,
        source: &HashMap<[u8; 32], PathBuf>,
        directory: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        if self.source == *source && self.directory == directory {
            return;
        }
        self.source.clone_from(source);
        self.directory = directory.to_path_buf();
        self.rebuild_entries();
        self.refilter(cx);
    }
    fn rebuild_entries(&mut self) {
        self.files = model::entries(&self.source);
        for file in &mut self.files {
            if let Some((name, source, size)) = self.metadata.get(&file.hash) {
                file.name.clone_from(name);
                file.source = Some(source.clone());
                file.size = Some(*size);
                file.kind = FileKind::of(std::path::Path::new(name));
            }
        }
        self.files.sort_by(|a, b| {
            a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id))
        });
    }
    fn sync_metadata(
        &mut self,
        messages: &[glyph_core::MessageRecord],
        chats: &[glyph_core::ChatRecord],
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for message in messages {
            let source = chats
                .iter()
                .find(|chat| chat.id == message.chat_id)
                .map(|chat| chat.title.clone())
                .unwrap_or_else(|| "Беседа".into());
            for attachment in &message.attachments {
                let next = (attachment.name.clone(), source.clone(), attachment.size);
                if self.metadata.get(&attachment.blob_hash.0) != Some(&next) {
                    self.metadata.insert(attachment.blob_hash.0, next);
                    changed = true;
                }
            }
        }
        if changed {
            self.rebuild_entries();
            self.refilter(cx);
        }
    }
    fn refilter(&mut self, cx: &mut Context<Self>) {
        self.visible = model::matching(&self.files, &self.search.read(cx).value(), self.kind);
        cx.notify();
    }
    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.files[self.visible[ix]];
        let detail = entry.clone();
        let icon = match entry.kind {
            FileKind::Images => IconName::Image,
            FileKind::Audio => IconName::Volume2,
            FileKind::Video => IconName::Video,
            _ => IconName::FileText,
        };
        Button::new(format!("vault-file-{}", entry.id))
            .ghost()
            .w_full()
            .h_16()
            .px_4()
            .justify_start()
            .text_left()
            .accessibility_label(format!("Сведения о файле {}", entry.name))
            .child(Icon::new(icon).small())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().text_base().truncate().child(entry.name.clone()))
                    .child(
                        div().text_xs().text_color(cx.theme().muted_foreground).child(
                            entry
                                .source
                                .as_ref()
                                .map(|s| format!("Из беседы: {s}"))
                                .unwrap_or_else(|| "Сохранён на этом устройстве".into()),
                        ),
                    ),
            )
            .child(Icon::new(IconName::ExternalLink).small())
            .on_click(move |_, window, cx| details::open_file_details(detail.clone(), window, cx))
            .into_any_element()
    }
}
impl Render for VaultFeature {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let directory = self.directory.clone();
        let mut tabs = TabsList::new();
        for (kind, key, label) in FileKind::ALL {
            tabs = tabs.child(
                TabsTrigger::new(format!("vault-kind-{key}"), label)
                    .active(self.kind == kind)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.kind = kind;
                        this.refilter(cx);
                    })),
            );
        }
        let body = if self.visible.is_empty() {
            let empty = self.files.is_empty();
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .p_6()
                .child(
                    div().max_w(gpui::rems(32.)).child(
                        Empty::new().header(
                            EmptyHeader::new()
                                .title(EmptyTitle::new().child(if empty {
                                    "Здесь будут ваши файлы"
                                } else {
                                    "Файлы не найдены"
                                }))
                                .description(EmptyDescription::new().child(if empty {
                                    "Файлы из бесед появятся здесь после загрузки на устройство."
                                } else {
                                    "Измените запрос или выберите другой тип файла."
                                })),
                        ),
                    ),
                )
                .into_any_element()
        } else {
            let view = cx.entity();
            uniform_list("vault-files", self.visible.len(), move |range, _, cx| {
                view.update(cx, |this, cx| {
                    range.map(|ix| this.render_row(ix, cx)).collect::<Vec<_>>()
                })
            })
            .size_full()
            .into_any_element()
        };
        v_flex()
            .size_full()
            .min_w_0()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .px_6()
                    .py_4()
                    .gap_3()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(div().text_lg().font_semibold().child("Файлы"))
                            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(
                                format!(
                                    "На устройстве: {} · найдено: {}",
                                    self.files.len(),
                                    self.visible.len()
                                ),
                            )),
                    )
                    .child(
                        Button::new("btn-open-storage-folder")
                            .outline()
                            .label("Папка хранения…")
                            .icon(IconName::Folder)
                            .disabled(directory.as_os_str().is_empty())
                            .on_click(move |_, window, cx| {
                                if open::that_detached(&directory).is_err() {
                                    window.push_notification(
                                        "Не удалось открыть папку хранения.",
                                        cx,
                                    );
                                }
                            }),
                    ),
            )
            .child(
                v_flex()
                    .px_6()
                    .pb_4()
                    .gap_3()
                    .child(
                        Input::new(&self.search)
                            .cleanable(true)
                            .accessibility_label("Поиск файлов")
                            .prefix(Icon::new(IconName::Search).small()),
                    )
                    .child(h_flex().flex_wrap().child(tabs)),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
    }
}
impl GlyphApp {
    pub fn render_vault_page(&self, _: &mut Window, _: &mut Context<Self>) -> AnyElement {
        self.vault.clone().into_any_element()
    }
    pub(crate) fn sync_vault(&self, cx: &mut Context<Self>) {
        self.vault.update(cx, |vault, cx| {
            vault.sync_metadata(&self.state().messages, &self.state().chats, cx);
            vault.sync(&self.state().media, &self.state().data_dir, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    use lawn_ui::Root;
    use lawn_ui::base::test_support::find;

    fn frame(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    #[gpui::test]
    fn query_survives_source_updates_and_rows_follow_filter(cx: &mut TestAppContext) {
        cx.update(lawn_ui::init);
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let vault = cx.new(|cx| VaultFeature::new(window, cx));
            view = Some(vault.clone());
            Root::new(vault, window, cx)
        });
        let view = view.unwrap();
        let files = HashMap::from([
            ([1; 32], PathBuf::from("notes.pdf")),
            ([2; 32], PathBuf::from("photo.jpg")),
        ]);
        view.update(cx, |this, cx| this.sync(&files, std::path::Path::new("."), cx));
        frame(cx);
        let input_id = cx.update(|_, cx| ("glyph-input", view.read(cx).search.entity_id()));
        let bounds = cx.update(|window, _| find(window, &[], &input_id.into()).unwrap().bounds());
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.simulate_input("notes");
        frame(cx);
        view.update(cx, |this, cx| {
            assert_eq!(this.visible.len(), 1);
            let mut updated = files.clone();
            updated.insert([3; 32], PathBuf::from("another.pdf"));
            this.sync(&updated, std::path::Path::new("."), cx);
            assert_eq!(this.search.read(cx).value().as_ref(), "notes");
            assert_eq!(this.visible.len(), 1);
        });
        frame(cx);
        let id = gpui::ElementId::Name(format!("vault-file-{}", hex::encode([1; 32])).into());
        cx.update(|window, _| assert!(find(window, &[], &id).unwrap().visible()));
        cx.update(|window, _| window.remove_window());
        drop(view);
        cx.run_until_parked();
    }
}
