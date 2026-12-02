#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{
    clear_scheduled_webview, dispatch, fast_open_enabled, dispatch_with_core_progress, dispatch_with_creation_progress,
    gui_singleton, ConsoleRequest, ConsoleViewer, CoreUpdatePhase, CreationPhase,
    VIEWER_WEBVIEW2_MISSING_EXIT,
};
pub mod about;
pub mod app_version;
pub mod app_icon;
pub mod build_commit;
pub mod diagnostics;

#[cfg(windows)]
pub mod installation;

#[cfg(windows)]
pub mod setup_probe;

#[cfg(windows)]
pub mod desktop_channel;
