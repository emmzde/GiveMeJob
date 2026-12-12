#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg == "--check-installation")
    {
        return givemejob_desktop_lib::check_installation();
    }
    givemejob_desktop_lib::run();
    std::process::ExitCode::SUCCESS
}
