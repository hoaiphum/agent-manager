#![windows_subsystem = "windows"]
use agent_manager::{quota, startup, vault};
mod gui;
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Unexpected arguments (including misspelled demo flags) never activate the live profile.
    gui::run(!args.is_empty());
}
