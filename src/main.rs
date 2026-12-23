#![windows_subsystem = "windows"]
#[macro_use]
mod language;
mod art;
mod bridge;
mod captions;
mod launch;
mod ui;

fn main() {
    ui::run();
}
