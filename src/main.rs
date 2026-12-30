#![windows_subsystem = "windows"]

mod app;
mod config;
mod diag;
mod log;
mod lyrics;
mod media;
mod net;
mod render;
mod util;
mod win;

fn main() {
    app::run();
}
