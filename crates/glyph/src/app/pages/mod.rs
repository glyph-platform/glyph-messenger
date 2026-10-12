pub mod ffmpeg_filters;
pub mod settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppPage {
    #[default]
    Chats,
    Settings,
    FfmpegFilters,
}
