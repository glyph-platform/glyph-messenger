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

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--clear-data" || a == "--clean-data") {
        let dir = glyph_core::data_dir();
        eprintln!("Clearing Glyph data directory: {}", dir.display());
        let report = glyph_core::clear_all_data(&dir);
        eprintln!(
            "Data directory cleared: freed {}, removed {} files",
            glyph_core::format_bytes(report.freed_bytes),
            report.deleted_files
        );
        if args.iter().any(|a| a == "--exit") {
            return;
        }
    } else if args.iter().any(|a| a == "--clear-cache" || a == "--clean-cache") {
        let dir = glyph_core::data_dir();
        eprintln!("Clearing Glyph cache in: {}", dir.display());
        let report = glyph_core::clear_cache(&dir);
        eprintln!(
            "Cache cleared: freed {}, removed {} files",
            glyph_core::format_bytes(report.freed_bytes),
            report.deleted_files
        );
        if args.iter().any(|a| a == "--exit") {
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
                cx.quit();
                return;
            }
        };
        app::start(cx, session);
    });
}
