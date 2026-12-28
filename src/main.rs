#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod camera;
mod model;
mod renderer;
mod standalone;
mod winc;

use std::{env, path::PathBuf};

fn main() -> Result<(), String> {
    let argument = env::args_os().nth(1);
    if argument.as_deref() == Some(std::ffi::OsStr::new("--winc")) {
        return winc::run().map_err(|error| error.to_string());
    }
    let result = standalone::run(argument.map(PathBuf::from));
    if let Err(error) = &result {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("无法启动 Winc 3D")
            .set_description(error)
            .show();
    }
    result
}
