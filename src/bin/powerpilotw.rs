#![windows_subsystem = "windows"]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let setup = args.first().map(|arg| arg == "setup").unwrap_or(false)
        || std::env::current_exe()
            .ok()
            .and_then(|path| path.file_stem().map(|stem| stem.to_string_lossy().to_ascii_lowercase()))
            .map(|stem| stem.contains("setup"))
            .unwrap_or(false);
    if setup {
        if let Err(err) = powerpilot::setup::run() {
            powerpilot::win::message_box(&format!("安装程序启动失败：{err:#}"), "电源管家");
        }
        return;
    }
    let result = if args.first().map(String::as_str) == Some("watchdog") {
        powerpilot::install::watchdog();
        Ok(())
    } else {
        powerpilot::ui::run_from_env()
    };
    if let Err(err) = result {
        powerpilot::win::message_box(&format!("电源管家启动失败：{err:#}"), "电源管家");
    }
}
