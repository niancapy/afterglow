#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

fn main() -> std::io::Result<()> {
    afterglow_lib::run()
}
