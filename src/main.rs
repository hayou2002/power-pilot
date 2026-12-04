use std::io::Read;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use powerpilot::ai;
use powerpilot::config::{self, PROFILE_KEYS};
use powerpilot::{engine, install, power, probe, rules, win, VERSION};

fn live_cpu() -> f64 {
    let mut prev = None;
    let _ = win::cpu_load_percent(&mut prev);
    thread::sleep(Duration::from_millis(300));
    win::cpu_load_percent(&mut prev)
}

fn status_json() -> Result<serde_json::Value> {
    let cfg = config::load_or_init()?;
    let power_status = win::power_status();
    let live = live_cpu();
    Ok(serde_json::json!({
        "app": cfg.app.display_name,
        "version": VERSION,
        "admin": win::is_admin(),
        "elevated": win::is_elevated(),
        "profile": cfg.state.active_profile,
        "label": config::profile_label(&cfg, &cfg.state.active_profile),
        "reason": cfg.state.last_reason,
        "reasonText": rules::reason_text(&cfg.state.last_reason),
        "auto": cfg.settings.auto,
        "bias": cfg.settings.bias,
        "cpu": live.round() as u32,
        "ac": power_status.ac,
        "battery": power_status.battery_percent,
        "manualUntil": cfg.state.manual_lock_until,
        "pausedUntil": cfg.state.paused_until,
        "keepAwake": cfg.settings.keep_awake,
        "preventSleep": cfg.settings.prevent_sleep,
        "lastAppliedAt": cfg.state.last_applied_at
    }))
}

fn set_profile(key: &str) -> Result<()> {
    if !win::is_admin() {
        bail!("切换电源方案需要管理员权限");
    }
    let mut cfg = config::load_or_init()?;
    power::ensure_plan(&mut cfg, key, false)?;
    power::activate(&cfg, key)?;
    cfg.state.active_profile = key.to_string();
    cfg.state.locked_profile = Some(key.to_string());
    cfg.state.manual_lock_until = Some(
        (chrono::Local::now() + chrono::Duration::minutes(60))
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string(),
    );
    cfg.state.last_reason = "manual".to_string();
    cfg.state.last_applied_at = Some(config::now_string());
    cfg.state.last_change_at = Some(config::now_string());
    config::save(&cfg)?;
    println!("{}", status_json()?);
    Ok(())
}

fn run_daemon() -> Result<()> {
    let cfg = config::load_or_init()?;
    let mut engine = engine::EngineHandle::start(cfg)?;
    loop {
        thread::sleep(Duration::from_secs(2));
        let snapshot = engine.snapshot();
        println!(
            "{} {} cpu={:.0}% ac={} battery={}%",
            config::profile_label(&snapshot.config, &snapshot.config.state.active_profile),
            snapshot.reason,
            snapshot.cpu,
            snapshot.ac,
            snapshot.battery
        );
    }
}

fn read_text_input(path: &str) -> Result<String> {
    if path == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        Ok(text)
    } else {
        Ok(std::fs::read_to_string(path)?)
    }
}

fn print_tuning(outcome: &ai::TuningOutcome) {
    println!("方案：{}", outcome.name);
    for line in &outcome.summary {
        println!("  · {line}");
    }
    for warning in &outcome.warnings {
        println!("  ! {warning}");
    }
}

fn apply_tuning(outcome: &ai::TuningOutcome) -> Result<()> {
    let backup = ai::backup_current(&outcome.name)?;
    println!("已备份：{}", backup.display());
    let id = ai::stage(&outcome.config, &outcome.name)?;
    println!("已提交后台应用，等待确认…");
    if let Some(result) = ai::wait_result(&id, Duration::from_secs(60)) {
        if result.ok {
            println!("{}", result.message);
            return Ok(());
        }
        bail!("{}", result.message);
    }
    if !ai::engine_alive() {
        config::save(&outcome.config)?;
        if win::is_admin() {
            let mut cfg = outcome.config.clone();
            power::ensure_all(&mut cfg, true)?;
            power::activate(&cfg, &cfg.state.active_profile)?;
            println!("后台未运行，已在当前权限下直接应用。");
        } else {
            println!("后台未运行，配置已保存；下次启动自动生效。");
        }
        return Ok(());
    }
    println!("已提交，但后台暂未确认；稍后用 powerpilot status 查看。");
    Ok(())
}

fn ai_command(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("prompt") | Some("connect") => {
            println!("{}", ai::connect_prompt());
            Ok(())
        }
        Some("context") => {
            let cfg = config::load_or_init()?;
            let text = serde_json::to_string_pretty(&ai::context(&cfg))?;
            if let Some(index) = args.iter().position(|arg| arg == "--out") {
                if let Some(path) = args.get(index + 1) {
                    std::fs::write(path, text)?;
                    println!("{path}");
                } else {
                    bail!("用法: powerpilot ai context [--out <file>]");
                }
            } else {
                println!("{text}");
            }
            Ok(())
        }
        Some("schema") => {
            println!("{}", serde_json::to_string_pretty(&ai::schema())?);
            Ok(())
        }
        Some("example") => {
            let cfg = config::load_or_init()?;
            println!("{}", ai::example_doc(&cfg));
            Ok(())
        }
        Some("validate") => {
            let path = args.get(1).context("用法: powerpilot ai validate <file|->")?;
            let cfg = config::load_or_init()?;
            let text = read_text_input(path)?;
            let outcome = ai::parse_tuning(&text, &cfg)?;
            print_tuning(&outcome);
            println!("校验通过。");
            Ok(())
        }
        Some("apply") => {
            let path = args.get(1).context("用法: powerpilot ai apply <file|-> [--dry-run]")?;
            let cfg = config::load_or_init()?;
            let text = read_text_input(path)?;
            let outcome = ai::parse_tuning(&text, &cfg)?;
            print_tuning(&outcome);
            if args.iter().any(|arg| arg == "--dry-run") {
                println!("仅校验，未应用。");
                return Ok(());
            }
            apply_tuning(&outcome)
        }
        Some("backups") => {
            let backups = ai::list_backups()?;
            if backups.is_empty() {
                println!("还没有 AI 调教备份。");
            } else {
                for (name, path) in backups {
                    println!("{name}    {}", path.display());
                }
            }
            Ok(())
        }
        Some("rollback") => {
            let target = args.get(1).map(String::as_str).unwrap_or("latest");
            let path = if target == "latest" {
                ai::latest_backup()?.context("没有可恢复的备份")?
            } else {
                PathBuf::from(target)
            };
            let config = ai::read_config_file(&path)?;
            ai::backup_current("before-rollback")?;
            let id = ai::stage(&config, "rollback")?;
            println!("正在恢复到 {}", path.display());
            if let Some(result) = ai::wait_result(&id, Duration::from_secs(60)) {
                if result.ok {
                    println!("已恢复上一版调教。");
                    return Ok(());
                }
                bail!("{}", result.message);
            }
            if !ai::engine_alive() {
                config::save(&config)?;
                println!("后台未运行，配置已写入；下次启动生效。");
                return Ok(());
            }
            println!("已提交恢复，后台暂未确认。");
            Ok(())
        }
        Some("result") => {
            if let Some(result) = ai::last_result() {
                println!("{}", serde_json::to_string_pretty(&result)?);
            } else {
                println!("还没有调教结果。");
            }
            Ok(())
        }
        _ => {
            println!(
                r#"AI 调教接口

用法:
  powerpilot ai context [--out <file>]     导出机器与当前参数，交给 AI
  powerpilot ai prompt                    打印可直接粘贴给 AI 的连接指令
  powerpilot ai schema                    查看 JSON 协议
  powerpilot ai example                   生成一个示例方案
  powerpilot ai validate <file|->         只校验，显示改动摘要
  powerpilot ai apply <file|->            校验、备份并交给后台应用
  powerpilot ai backups                   列出调教备份
  powerpilot ai rollback [latest|<file>]  恢复上一版
  powerpilot ai result                    查看最近一次应用结果
"#
            );
            Ok(())
        }
    }
}

fn help() {
    println!(
        r#"电源管家 PowerPilot {VERSION}

用法:
  powerpilot status                查看当前状态（JSON）
  powerpilot probe                 查看硬件信息（JSON）
  powerpilot probe-export          导出硬件报告 probe.json
  powerpilot set eco|balanced|performance
  powerpilot auto on|off
  powerpilot lock 60               锁定当前方案 60 分钟
  powerpilot unlock                取消手动锁定
  powerpilot pause 60              暂停自动切换 60 分钟（0 表示恢复）
  powerpilot export                导出三个 .pow 方案文件
  powerpilot ai <子命令>           AI 调教接口（prompt/context/schema/validate/apply/rollback）
  powerpilot install [--no-start]  安装开机自启和看门狗
  powerpilot uninstall [--remove-data]
  powerpilot watchdog              看门狗检查（由计划任务调用）
  powerpilot daemon                前台运行规则引擎（调试）
  powerpilot tray                  打开托盘界面

直接运行不带参数会显示本帮助。托盘界面由 powerpilotw.exe 提供。
"#
    );
}

fn main() {
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleOutputCP(65001);
        windows_sys::Win32::System::Console::SetConsoleCP(65001);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result: Result<()> = (|| {
        match args.first().map(String::as_str) {
            None | Some("help") | Some("--help") => {
                help();
                Ok(())
            }
            Some("status") => {
                println!("{}", serde_json::to_string_pretty(&status_json()?)?);
                Ok(())
            }
            Some("probe") => {
                println!("{}", serde_json::to_string_pretty(&probe::probe())?);
                Ok(())
            }
            Some("probe-export") => {
                let cfg = config::load_or_init()?;
                let data = serde_json::json!({
                    "generatedAt": config::now_string(),
                    "app": cfg.app,
                    "machine": cfg.machine,
                    "settings": cfg.settings,
                    "profiles": cfg.profiles,
                    "rules": cfg.rules
                });
                let path = config::data_dir().join("probe.json");
                std::fs::write(&path, serde_json::to_string_pretty(&data)?)?;
                println!("{}", path.display());
                Ok(())
            }
            Some("ai") => ai_command(&args[1..]),
            Some("set") => {
                let key = args.get(1).map(String::as_str).unwrap_or("");
                if !PROFILE_KEYS.contains(&key) {
                    bail!("用法: powerpilot set eco|balanced|performance");
                }
                set_profile(key)
            }
            Some("auto") => {
                let mut cfg = config::load_or_init()?;
                cfg.settings.auto = args.get(1).map(String::as_str) != Some("off");
                config::save(&cfg)?;
                println!("{}", serde_json::to_string_pretty(&status_json()?)?);
                Ok(())
            }
            Some("lock") => {
                let mut cfg = config::load_or_init()?;
                let minutes = args
                    .get(1)
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(60);
                cfg.state.locked_profile = Some(cfg.state.active_profile.clone());
                cfg.state.manual_lock_until = Some(
                    (chrono::Local::now() + chrono::Duration::minutes(minutes))
                        .format("%Y-%m-%dT%H:%M:%S")
                        .to_string(),
                );
                config::save(&cfg)?;
                println!("{}", serde_json::to_string_pretty(&status_json()?)?);
                Ok(())
            }
            Some("unlock") => {
                let mut cfg = config::load_or_init()?;
                cfg.state.manual_lock_until = None;
                cfg.state.locked_profile = None;
                config::save(&cfg)?;
                println!("{}", serde_json::to_string_pretty(&status_json()?)?);
                Ok(())
            }
            Some("pause") => {
                let mut cfg = config::load_or_init()?;
                let minutes = args
                    .get(1)
                    .and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or(60);
                cfg.state.paused_until = if minutes == 0 {
                    None
                } else {
                    Some(
                        (chrono::Local::now() + chrono::Duration::minutes(minutes))
                            .format("%Y-%m-%dT%H:%M:%S")
                            .to_string(),
                    )
                };
                config::save(&cfg)?;
                println!("{}", serde_json::to_string_pretty(&status_json()?)?);
                Ok(())
            }
            Some("export") => {
                if !win::is_admin() {
                    bail!("导出方案需要管理员权限");
                }
                let mut cfg = config::load_or_init()?;
                for path in power::export_all(&mut cfg)? {
                    println!("{path}");
                }
                Ok(())
            }
            Some("install") => {
                if !win::is_admin() {
                    if win::relaunch_as_admin(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()) {
                        return Ok(());
                    }
                    bail!("安装需要管理员权限");
                }
                let no_start = args.iter().any(|a| a == "--no-start");
                install::install(no_start)?;
                println!(
                    "安装完成。{}",
                    if no_start {
                        "开机自启任务已创建。"
                    } else {
                        "托盘程序已启动，开机自启任务已创建。"
                    }
                );
                println!("\n{}", ai::connect_prompt());
                Ok(())
            }
            Some("uninstall") => {
                if !win::is_admin() {
                    if win::relaunch_as_admin(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()) {
                        return Ok(());
                    }
                    bail!("卸载需要管理员权限");
                }
                let remove_data = args.iter().any(|a| a == "--remove-data");
                install::uninstall(remove_data)?;
                println!("卸载完成。");
                Ok(())
            }
            Some("watchdog") => {
                install::watchdog();
                Ok(())
            }
            Some("debug") => {
                let guid = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
                let out = crate::win::command("powercfg.exe")
                    .args(["/duplicatescheme", "SCHEME_BALANCED", guid])
                    .output()?;
                println!("status={:?}", out.status);
                println!("stdout={}", win::decode_console(&out.stdout));
                println!("stderr={}", win::decode_console(&out.stderr));
                let groups = crate::win::command("whoami.exe")
                    .args(["/groups"])
                    .output()?;
                for line in win::decode_console(&groups.stdout).lines() {
                    if line.contains("S-1-16-") {
                        println!("{line}");
                    }
                }
                if let Ok(where_out) = crate::win::command("where.exe")
                    .arg("powercfg.exe")
                    .output()
                {
                    println!("where={}", win::decode_console(&where_out.stdout));
                }
                println!("cwd={:?}", std::env::current_dir());
                println!("user={:?}", std::env::var("USERNAME"));
                let _ = crate::win::command("powercfg.exe")
                    .args(["/delete", guid])
                    .output();
                Ok(())
            }
            Some("daemon") => run_daemon(),
            Some("tray") => {
                let exe = config::data_dir().join("app").join("powerpilotw.exe");
                if exe.exists() {
                    crate::win::command(exe).spawn()?;
                    Ok(())
                } else {
                    bail!("还没有安装，请先运行 powerpilot.exe install")
                }
            }
            Some(other) => {
                help();
                eprintln!("未知命令: {other}");
                Ok(())
            }
        }
    })();

    if let Err(err) = result {
        eprintln!("错误: {err:#}");
        std::process::exit(1);
    }
}
