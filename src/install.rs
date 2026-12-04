use std::fs;
use std::path::{Path, PathBuf};
use anyhow::{bail, Context, Result};

use crate::config;

pub fn app_exe_path() -> PathBuf {
    config::data_dir().join("app").join("powerpilotw.exe")
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn user_id() -> String {
    let domain = std::env::var("USERDOMAIN").unwrap_or_else(|_| ".".to_string());
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string());
    format!("{domain}\\{user}")
}

fn write_utf16(path: &Path, text: &str) -> Result<()> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

fn main_task_xml(exe: &Path) -> String {
    let user = xml_escape(&user_id());
    let exe = xml_escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>PowerPilot - 自动切换电源方案并保持 Codex 运行</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>PT15S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>5</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>"#
    )
}

fn watchdog_task_xml(exe: &Path) -> String {
    let user = xml_escape(&user_id());
    let exe = xml_escape(&exe.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>PowerPilot watchdog</Description>
  </RegistrationInfo>
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>2020-01-01T00:00:00</StartBoundary>
      <Enabled>true</Enabled>
      <ScheduleByDay>
        <DaysInterval>1</DaysInterval>
      </ScheduleByDay>
      <Repetition>
        <Interval>PT5M</Interval>
        <Duration>P1D</Duration>
        <StopAtDurationEnd>false</StopAtDurationEnd>
      </Repetition>
    </CalendarTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT5M</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>watchdog</Arguments>
    </Exec>
  </Actions>
</Task>"#
    )
}

fn run_task_create(name: &str, xml_path: &Path) -> Result<()> {
    let output = crate::win::command("schtasks.exe")
        .args([
            "/Create",
            "/TN",
            name,
            "/XML",
            &xml_path.to_string_lossy(),
            "/F",
        ])
        .output()
        .context("run schtasks")?;
    if !output.status.success() {
        bail!(
            "schtasks create {name} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

fn stop_running() {
    let _ = crate::win::command("taskkill.exe")
        .args(["/IM", "powerpilotw.exe", "/F"])
        .output();
    if let Ok(pid) = fs::read_to_string(config::pid_path()) {
        if let Ok(pid) = pid.trim().parse::<u32>() {
            let _ = crate::win::command("taskkill.exe")
                .args(["/PID", &pid.to_string(), "/F"])
                .output();
        }
    }
}

fn copy_binaries(app_dir: &Path) -> Result<()> {
    let source_dir = config::exe_dir();
    for name in ["powerpilot.exe", "powerpilotw.exe"] {
        let source = source_dir.join(name);
        let target = app_dir.join(name);
        if source.exists() && source != target {
            fs::copy(&source, &target)
                .with_context(|| format!("copy {} -> {}", source.display(), target.display()))?;
            let target_s = target.to_string_lossy().to_string();
            let _ = crate::win::command("icacls.exe")
                .args([target_s.as_str(), "/setintegritylevel", "Medium"])
                .output();
        }
    }
    let app_dir_s = app_dir.to_string_lossy().to_string();
    let _ = crate::win::command("icacls.exe")
        .args([app_dir_s.as_str(), "/setintegritylevel", "(OI)(CI)Medium"])
        .output();
    Ok(())
}

fn copy_template() -> Result<()> {
    let target_dir = config::data_dir().join("config");
    fs::create_dir_all(&target_dir)?;
    if let Some(source) = config::template_path() {
        let target = target_dir.join("default-config.json");
        if source != target {
            fs::copy(&source, &target)?;
        }
    }
    Ok(())
}

fn copy_icon() -> Result<()> {
    let candidates = [
        config::exe_dir().join("icon.ico"),
        config::exe_dir().join("assets").join("icon.ico"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("icon.ico"),
    ];
    if let Some(source) = candidates.into_iter().find(|p| p.exists()) {
        let target = config::data_dir().join("icon.ico");
        if source != target {
            fs::copy(source, target)?;
        }
    }
    Ok(())
}

fn install_ai_files() -> Result<()> {
    let dir = config::data_dir().join("ai");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("powerpilot-tuning.md"), crate::ai::SKILL_MD)?;
    let prompt = crate::ai::connect_prompt();
    fs::write(dir.join("connect.txt"), &prompt)?;
    fs::write(
        dir.join("README.md"),
        format!(
            "# PowerPilot AI 连接\n\n把下面的提示词整段复制给 Codex、Claude Code 或其他能运行命令的 AI：\n\n```text\n{prompt}```\n"
        ),
    )?;

    if let Ok(home) = std::env::var("USERPROFILE") {
        for root in [".codex\\skills", ".agents\\skills", ".claude\\skills"] {
            let base = PathBuf::from(&home).join(root);
            if !base.exists() {
                continue;
            }
            let target = base.join("powerpilot-tuning");
            fs::create_dir_all(&target)?;
            let skill = target.join("SKILL.md");
            let outdated = fs::read_to_string(&skill)
                .map(|text| !text.contains("goal"))
                .unwrap_or(true);
            if outdated {
                fs::write(&skill, crate::ai::SKILL_MD)?;
            }
        }
    }
    Ok(())
}

fn create_shortcut() -> Result<()> {
    let script = format!(
        r#"$ws = New-Object -ComObject WScript.Shell
$old = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\电源管家 PowerPilot'
if (Test-Path $old) {{ Remove-Item -LiteralPath $old -Recurse -Force }}
$oldLink = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\电源管家 PowerPilot.lnk'
if (Test-Path $oldLink) {{ Remove-Item -LiteralPath $oldLink -Force }}
$folder = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\PowerPilot'
New-Item -ItemType Directory -Force -Path $folder | Out-Null
$targets = @(
  (Join-Path $folder 'PowerPilot 电源管家.lnk'),
  (Join-Path ([Environment]::GetFolderPath('Desktop')) 'PowerPilot 电源管家.lnk')
)
foreach ($path in $targets) {{
  $s = $ws.CreateShortcut($path)
  $s.TargetPath = '{}'
  $s.WorkingDirectory = '{}'
  $s.IconLocation = '{}'
  $s.Description = '电源管家 PowerPilot'
  $s.Save()
}}
$u = $ws.CreateShortcut((Join-Path $folder 'Uninstall PowerPilot.lnk'))
$u.TargetPath = '{}'
$u.Arguments = 'uninstall'
$u.WorkingDirectory = '{}'
$u.IconLocation = '{}'
$u.Description = '卸载 电源管家 PowerPilot'
$u.Save()
$a = $ws.CreateShortcut((Join-Path $folder 'PowerPilot AI 连接说明.lnk'))
$a.TargetPath = '{}'
$a.WorkingDirectory = '{}'
$a.Description = '给 AI 的连接说明'
$a.Save()
"#,
        app_exe_path().to_string_lossy().replace('\'', "''"),
        config::data_dir().join("app").to_string_lossy().replace('\'', "''"),
        config::data_dir()
            .join("icon.ico")
            .to_string_lossy()
            .replace('\'', "''"),
        config::data_dir().join("app").join("powerpilot.exe").to_string_lossy().replace('\'', "''"),
        config::data_dir().join("app").to_string_lossy().replace('\'', "''"),
        config::data_dir().join("icon.ico").to_string_lossy().replace('\'', "''"),
        config::data_dir().join("ai").join("connect.txt").to_string_lossy().replace('\'', "''"),
        config::data_dir().join("ai").to_string_lossy().replace('\'', "''")
    );
    let script_path = std::env::temp_dir().join("powerpilot-shortcut.ps1");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(script.as_bytes());
    fs::write(&script_path, bytes)?;
    let status = crate::win::command("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script_path.to_string_lossy(),
        ])
        .status();
    let _ = fs::remove_file(script_path);
    status.context("create shortcut")?;
    Ok(())
}

fn dir_size_kb(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total += meta.len();
                } else if meta.is_dir() {
                    total += dir_size_kb(&entry.path()) * 1024;
                }
            }
        }
    }
    total / 1024
}

fn reg_add(key: &str, name: &str, kind: &str, value: &str) {
    let _ = crate::win::command("reg.exe")
        .args([
            "add", key, "/v", name, "/t", kind, "/d", value, "/f",
        ])
        .output();
}

fn register_uninstall() {
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PowerPilot";
    let data = config::data_dir();
    let exe = data.join("app").join("powerpilot.exe");
    let icon = data.join("icon.ico");
    let app_dir = data.join("app");
    let uninstall = format!("\"{}\" uninstall", exe.display());
    let install_date = chrono::Local::now().format("%Y%m%d").to_string();
    let size = dir_size_kb(&app_dir).to_string();
    for (name, kind, value) in [
        ("DisplayName", "REG_SZ", "电源管家 PowerPilot".to_string()),
        ("DisplayVersion", "REG_SZ", crate::VERSION.to_string()),
        ("Publisher", "REG_SZ", "PowerPilot".to_string()),
        ("InstallLocation", "REG_SZ", data.display().to_string()),
        ("DisplayIcon", "REG_SZ", icon.display().to_string()),
        ("UninstallString", "REG_SZ", uninstall.clone()),
        ("QuietUninstallString", "REG_SZ", uninstall),
        ("InstallDate", "REG_SZ", install_date),
        ("EstimatedSize", "REG_DWORD", size),
        ("NoModify", "REG_DWORD", "1".to_string()),
        ("NoRepair", "REG_DWORD", "1".to_string()),
    ] {
        reg_add(KEY, name, kind, &value);
    }
    reg_add(r"HKCU\Software\PowerPilot", "InstallPath", "REG_SZ", &data.display().to_string());
    reg_add(r"HKCU\Software\PowerPilot", "Version", "REG_SZ", crate::VERSION);
}

fn unregister_uninstall() {
    let _ = crate::win::command("reg.exe")
        .args([
            r"delete",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\PowerPilot",
            "/f",
        ])
        .output();
    let _ = crate::win::command("reg.exe")
        .args([r"delete", r"HKCU\Software\PowerPilot", "/f"])
        .output();
}

pub fn install(no_start: bool) -> Result<()> {
    if !crate::win::is_admin() {
        bail!("需要管理员权限：请右键以管理员身份运行，或运行 powerpilot.exe install");
    }
    let data = config::data_dir();
    let app_dir = data.join("app");
    fs::create_dir_all(&app_dir)?;
    fs::create_dir_all(config::plans_dir())?;
    fs::create_dir_all(config::logs_dir())?;

    stop_running();
    copy_binaries(&app_dir)?;
    copy_template()?;
    copy_icon()?;
    let _ = config::load_or_init()?;
    install_ai_files()?;

    let xml_dir = data.join("tasks");
    fs::create_dir_all(&xml_dir)?;
    let main_xml = xml_dir.join("main.xml");
    let watchdog_xml = xml_dir.join("watchdog.xml");
    write_utf16(&main_xml, &main_task_xml(&app_exe_path()))?;
    write_utf16(&watchdog_xml, &watchdog_task_xml(&app_exe_path()))?;
    run_task_create("PowerPilot", &main_xml)?;
    run_task_create("PowerPilot-Watchdog", &watchdog_xml)?;
    create_shortcut()?;
    register_uninstall();

    if !no_start {
        let _ = crate::win::command(app_exe_path()).arg("--show").spawn();
    }
    Ok(())
}

pub fn uninstall(remove_data: bool) -> Result<()> {
    if !crate::win::is_admin() {
        bail!("需要管理员权限");
    }
    stop_running();
    for name in ["PowerPilot", "PowerPilot-Watchdog"] {
        let _ = crate::win::command("schtasks.exe")
            .args(["/Delete", "/TN", name, "/F"])
            .output();
    }
    unregister_uninstall();
    if let Ok(appdata) = std::env::var("APPDATA") {
        let programs = PathBuf::from(&appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        for name in ["PowerPilot", "电源管家 PowerPilot"] {
            let folder = programs.join(name);
            if folder.ends_with(name) {
                let _ = fs::remove_dir_all(folder);
            }
        }
        let old = programs.join("电源管家 PowerPilot.lnk");
        let _ = fs::remove_file(old);
    }
    if let Ok(desktop) = std::env::var("USERPROFILE") {
        for name in ["PowerPilot 电源管家.lnk", "电源管家 PowerPilot.lnk"] {
            let shortcut = PathBuf::from(&desktop).join("Desktop").join(name);
            let _ = fs::remove_file(shortcut);
        }
    }
    if remove_data {
        let data = config::data_dir();
        let canonical = data.canonicalize().unwrap_or_else(|_| data.clone());
        if canonical.ends_with("PowerPilot") {
            fs::remove_dir_all(&canonical)?;
        }
    }
    Ok(())
}

pub fn is_autostart_enabled() -> bool {
    crate::win::command("schtasks.exe")
        .args(["/Query", "/TN", "PowerPilot"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn set_autostart(enabled: bool) -> Result<()> {
    let action = if enabled { "/ENABLE" } else { "/DISABLE" };
    let output = crate::win::command("schtasks.exe")
        .args(["/Change", "/TN", "PowerPilot", action])
        .output()?;
    if !output.status.success() {
        bail!("schtasks change failed");
    }
    Ok(())
}

pub fn watchdog() {
    let app = app_exe_path();
    if !app.exists() {
        return;
    }
    let pid = fs::read_to_string(config::pid_path())
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());
    let alive = pid
        .map(|pid| {
            crate::win::command("tasklist.exe")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains("powerpilotw"))
                .unwrap_or(false)
        })
        .unwrap_or(false);
    let stale = fs::metadata(config::heartbeat_path())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs() > 600)
        .unwrap_or(true);

    if alive && !stale {
        return;
    }
    if alive {
        if let Some(pid) = pid {
            let _ = crate::win::command("taskkill.exe")
                .args(["/PID", &pid.to_string(), "/F"])
                .output();
        }
    }
    let _ = crate::win::command(app).spawn();
}
