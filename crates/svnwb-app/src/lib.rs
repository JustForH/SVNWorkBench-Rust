//! SVNWorkBench 的 CPUI 界面层。

pub mod app;
pub mod browser;
mod external;
pub mod icons;
pub mod sample;
pub mod search;
pub mod svn_command;
pub mod syntax;
pub mod theme;
pub mod theme_registry;
pub mod widgets;

use std::time::Instant;

pub use app::WorkbenchApp;

/// 启动 GUI 主循环。`started_at` 用于打点冷启动到首帧的耗时。
pub fn run(started_at: Instant, initial_wc: Option<String>) -> Result<(), cpui::Error> {
    let app = WorkbenchApp::new(started_at, initial_wc);
    let options = app::options(app.initial_theme());
    cpui::run(options, app)
}
