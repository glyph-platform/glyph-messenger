mod app;
mod call_window;
mod prefs;
pub mod updater;

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};
use tracing_subscriber::EnvFilter;

gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Users,
        Phone,
        PhoneCall,
        PhoneOff,
        PhoneIncoming,
        Video,
        VideoOff,
        Paperclip,
        Send,
        MessageSquare,
        MessagesSquare,
        UserPlus,
        Mic,
        MicOff,
        CheckCheck,
        Image,
        Maximize,
        Minimize,
        Volume2,
        VolumeX,
        Cloud,
        CloudOff,
        Lock,
        Shield,
        RefreshCw,
    ]
);

struct GlyphAssets;

impl AssetSource for GlyphAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::AllAssets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn setup_panic_hook() {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let backtrace = std::backtrace::Backtrace::capture();
        let payload = if let Some(s) = panic_info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = panic_info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "Unknown panic payload".to_string()
        };
        let location = panic_info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let thread_name = std::thread::current().name().unwrap_or("unnamed").to_string();
        let timestamp = glyph_protocol::unix_now_ms();

        let crash_text = format!(
            "=== GLYPH CRASH REPORT ===\nTimestamp (ms): {timestamp}\nThread: '{thread_name}'\nLocation: {location}\nMessage: {payload}\n\nStack Backtrace:\n{backtrace}\n==========================\n\n"
        );

        eprintln!("{crash_text}");
        tracing::error!("{crash_text}");

        let data_dir = glyph_core::data_dir();
        if let Ok(()) = std::fs::create_dir_all(&data_dir) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(data_dir.join("crash.log"))
            {
                let _ = f.write_all(crash_text.as_bytes());
                let _ = f.flush();
            }
        }

        prev_hook(panic_info);
    }));
}

fn main() {
    setup_panic_hook();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("glyph=info,glyph_net=info,iroh=warn")),
        )
        .init();

    let mut pargs = pico_args::Arguments::from_env();
    if pargs.contains(["-h", "--help"]) {
        eprintln!("Glyph — a peer-to-peer messenger\n\nOptions:\n  --clear-data, --clean-data   Clear local database and cache\n  --clear-cache, --clean-cache Clear temporary media and updates\n  --exit                       Exit after maintenance commands\n  -h, --help                   Print help information");
        return;
    }

    let should_clear_data = pargs.contains("--clear-data") || pargs.contains("--clean-data");
    let should_clear_cache = pargs.contains("--clear-cache") || pargs.contains("--clean-cache");
    let should_exit = pargs.contains("--exit");

    if should_clear_data {
        let dir = glyph_core::data_dir();
        eprintln!("Clearing Glyph data directory: {}", dir.display());
        let report = glyph_core::clear_all_data(&dir);
        eprintln!(
            "Data directory cleared: freed {}, removed {} files",
            glyph_core::format_bytes(report.freed_bytes),
            report.deleted_files
        );
        if should_exit {
            return;
        }
    } else if should_clear_cache {
        let dir = glyph_core::data_dir();
        eprintln!("Clearing Glyph cache in: {}", dir.display());
        let report = glyph_core::clear_cache(&dir);
        eprintln!(
            "Cache cleared: freed {}, removed {} files",
            glyph_core::format_bytes(report.freed_bytes),
            report.deleted_files
        );
        if should_exit {
            return;
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("glyph-net")
        .build()
        .expect("tokio runtime");
    let handle = rt.handle().clone();
    std::thread::Builder::new()
        .name("glyph-tokio".into())
        .spawn(move || {
            let _keep = rt;
            std::thread::park();
        })
        .expect("park tokio");

    gpui_kit::application().with_assets(GlyphAssets).run(move |cx| {
        updater::init(handle.clone());
        gpui_kit::init(cx);
        prefs::Preferences::init(cx);
        let ticket = prefs::Preferences::global(cx).server_ticket.clone();
        if !ticket.trim().is_empty() && std::env::var("GLYPH_SERVER_TICKET").is_err() {
            unsafe {
                std::env::set_var("GLYPH_SERVER_TICKET", &ticket);
            }
        }
        cx.set_global(updater::UpdaterState::default());
        cx.set_global(prefs::AudioTestState::default());
        let session = match handle.block_on(glyph_core::Session::start(None)) {
            Ok(session) => session,
            Err(err) => {
                tracing::error!("failed to start session: {err:#}");
                if err.is_already_running() && try_activate_existing_window() {
                    tracing::info!(
                        "Existing Glyph window brought to foreground; exiting duplicate process"
                    );
                    cx.quit();
                    return;
                }
                show_startup_error(cx, err);
                return;
            }
        };
        app::start(cx, session);
    });
}

#[cfg(target_os = "windows")]
fn try_activate_existing_window() -> bool {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, SW_RESTORE,
        SetForegroundWindow, ShowWindow,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let found = lparam as *mut HWND;
        unsafe {
            if IsWindowVisible(hwnd) != 0 {
                let len = GetWindowTextLengthW(hwnd);
                if len > 0 {
                    let mut title = vec![0u16; (len + 1) as usize];
                    let copied = GetWindowTextW(hwnd, title.as_mut_ptr(), len + 1);
                    if copied > 0 {
                        let s = String::from_utf16_lossy(&title[..copied as usize]);
                        if s.contains("Glyph") {
                            *found = hwnd;
                            return 0;
                        }
                    }
                }
            }
        }
        1
    }

    unsafe {
        let mut target_hwnd: HWND = 0;
        EnumWindows(Some(enum_proc), &mut target_hwnd as *mut HWND as LPARAM);
        if target_hwnd != 0 {
            if IsIconic(target_hwnd) != 0 {
                ShowWindow(target_hwnd, SW_RESTORE);
            }
            SetForegroundWindow(target_hwnd);
            return true;
        }
    }
    false
}

#[cfg(not(target_os = "windows"))]
fn try_activate_existing_window() -> bool {
    false
}

struct StartupErrorView {
    err: String,
    is_already_running: bool,
}

impl gpui_kit::Render for StartupErrorView {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::component::button::{Button, ButtonVariants};
        use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
        use gpui_kit::prelude::*;

        let theme = cx.theme();
        let is_running = self.is_already_running;
        let err_text = self.err.clone();

        let (title, message) = if is_running {
            (
                "Glyph уже запущен",
                "Другой экземпляр приложения уже использует базу данных.\nПроверьте системный трей или закройте второй процесс перед повторным запуском.",
            )
        } else {
            (
                "Ошибка запуска приложения",
                "Не удалось инициализировать сессию Glyph. Проверьте права доступа к файлам или журнал сбоев.",
            )
        };

        v_flex()
            .w_full()
            .h_full()
            .p_6()
            .gap_4()
            .bg(theme.background)
            .justify_between()
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        h_flex().gap_2_5().items_center().child(
                            gpui_kit::div()
                                .text_lg()
                                .font_bold()
                                .text_color(if is_running { theme.primary } else { theme.danger })
                                .child(title),
                        ),
                    )
                    .child(
                        gpui_kit::div().text_sm().text_color(theme.muted_foreground).child(message),
                    )
                    .when(!is_running, |this| {
                        this.child(
                            gpui_kit::div()
                                .p_2_5()
                                .rounded(theme.radius)
                                .bg(theme.muted.opacity(0.3))
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .text_color(theme.foreground)
                                .child(err_text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("btn-open-data-dir")
                            .outline()
                            .label("Открыть папку данных")
                            .on_click(|_, _, _| {
                                let _ = open::that(glyph_core::data_dir());
                            }),
                    )
                    .child(Button::new("btn-close-error").primary().label("Закрыть").on_click(
                        |_, _, cx| {
                            cx.quit();
                        },
                    )),
            )
    }
}

fn show_startup_error(cx: &mut gpui_kit::App, err: glyph_core::CoreError) {
    use gpui_kit::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
    let is_already_running = err.is_already_running();
    let err_str = err.to_string();
    let bounds = Bounds::centered(None, size(px(480.), px(260.)), cx);
    let _ = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(400.), px(220.))),
            ..gpui_kit::component::TitleBar::window_options()
        },
        |window, cx| {
            crate::prefs::Preferences::global(cx).clone().apply(Some(window), cx);
            window.on_window_should_close(cx, |_, cx| {
                cx.quit();
                true
            });
            let view = cx.new(|_| StartupErrorView { err: err_str, is_already_running });
            window.activate_window();
            cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
        },
    );
}
