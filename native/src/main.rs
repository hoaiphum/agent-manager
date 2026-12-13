#![windows_subsystem = "windows"]
use agent_manager::{quota, startup, vault};
mod gui;
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // Unexpected arguments (including misspelled demo flags) never activate the live profile.
    let background = args.len() == 1 && (args[0] == startup::TRAY_ARG || args[0] == "--tray-demo");
    let demo = !args.is_empty() && !(args.len() == 1 && args[0] == startup::TRAY_ARG);
    gui::run(demo, background);
}
