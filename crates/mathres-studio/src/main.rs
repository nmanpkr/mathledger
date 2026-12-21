//! MathResearch Studio: native desktop interface over `mathres-core`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod editor;
mod graph_view;
mod markdown;
mod mathview;
mod session;
mod theme;
#[cfg(test)]
mod ui_tests;
mod views;

use eframe::egui;

const HELP: &str = "Usage: mathres-studio [PROJECT]

Opens the project in PROJECT (a directory or a project.mathres file), or the start screen.";

fn main() -> eframe::Result {
    let arg = std::env::args_os().nth(1);
    if arg.as_ref().is_some_and(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into())).with_writer(std::io::stderr).init();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("MathResearch Studio").with_inner_size([1440.0, 900.0]).with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("mathres-studio", opts, Box::new(move |cc| Ok(Box::new(app::App::new(cc, arg.map(Into::into))))))
}
