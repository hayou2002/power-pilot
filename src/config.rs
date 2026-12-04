use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub display_name: String,
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub cpu: String,
    pub cores: u32,
    pub threads: u32,
    pub base_mhz: u32,
    pub gpu: String,
    pub ram_gb: f64,
    pub model: String,
    pub vendor: String,
    pub has_battery: bool,
    pub windows: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub auto: bool,
    pub bias: String,
    pub keep_awake: bool,
    pub prevent_sleep: bool,
    pub apply_on_start: bool,
    pub start_minimized: bool,
    pub sample_seconds: u32,
    pub min_dwell_seconds: u32,
    pub promote_samples: u32,
    pub demote_samples: u32,
    pub high_cpu: u32,
    pub low_cpu: u32,
    pub idle_minutes_for_eco: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub label: String,
    #[serde(default)]
    pub goal: String,
    pub plan_name: String,
    pub guid: String,
    pub max_state_ac: u32,
    pub max_state_dc: u32,
    pub min_state_ac: u32,
    pub min_state_dc: u32,
    pub boost_mode_ac: u32,
    pub boost_mode_dc: u32,
    pub epp_ac: u32,
    pub epp_dc: u32,
    pub cooling_ac: u32,
    pub cooling_dc: u32,
    pub description: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TimeRule {
    pub id: String,
    pub label: String,
    pub start: String,
    pub end: String,
    pub profile: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRule {
    pub process: String,
    pub profile: String,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    pub time_rules: Vec<TimeRule>,
    pub process_rules: Vec<ProcessRule>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeState {
    pub active_profile: String,
    pub last_reason: String,
    pub last_applied_at: Option<String>,
    pub last_change_at: Option<String>,
    pub manual_lock_until: Option<String>,
    pub locked_profile: Option<String>,
    pub paused_until: Option<String>,
    pub promote_count: u32,
    pub demote_count: u32,
    pub ewma: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub version: u32,
    pub app: AppInfo,
    pub machine: Machine,
    pub settings: Settings,
    pub profiles: BTreeMap<String, Profile>,
    pub rules: Rules,
    pub state: RuntimeState,
}

impl Default for Config {
    fn default() -> Self {
        serde_json::from_str(include_str!("../config/default-config.json"))
            .expect("embedded default config must be valid")
    }
}

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("POWERPILOT_DATA") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("PowerPilot")
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

pub fn plans_dir() -> PathBuf {
    data_dir().join("plans")
}

pub fn logs_dir() -> PathBuf {
    data_dir().join("logs")
}

pub fn heartbeat_path() -> PathBuf {
    data_dir().join("heartbeat.txt")
}

pub fn pid_path() -> PathBuf {
    data_dir().join("pid.txt")
}

pub fn ensure_dirs() -> Result<()> {
    for dir in [data_dir(), plans_dir(), logs_dir()] {
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    }
    Ok(())
}

pub fn template_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let exe = exe_dir();
    candidates.push(exe.join("config").join("default-config.json"));
    candidates.push(exe.join("..").join("config").join("default-config.json"));
    candidates.push(
        exe.join("..")
            .join("..")
            .join("config")
            .join("default-config.json"),
    );
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("config")
            .join("default-config.json"),
    );
    candidates.into_iter().find(|p| p.exists())
}

fn load_template() -> Result<Value> {
    if let Some(path) = template_path() {
        let text = fs::read_to_string(&path)
            .with_context(|| format!("read template {}", path.display()))?;
        return Ok(serde_json::from_str(&text)?);
    }
    Ok(serde_json::to_value(Config::default())?)
}

fn merge_json(base: &mut Value, overlay: &Value) {
    if let (Some(base_obj), Some(overlay_obj)) = (base.as_object_mut(), overlay.as_object()) {
        for (key, value) in overlay_obj {
            if let Some(existing) = base_obj.get_mut(key) {
                if existing.is_object() && value.is_object() {
                    merge_json(existing, value);
                    continue;
                }
            }
            base_obj.insert(key.clone(), value.clone());
        }
    }
}

pub fn load_or_init() -> Result<Config> {
    ensure_dirs()?;
    let path = config_path();
    let mut base = load_template()?;

    if path.exists() {
        let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let loaded: Value = serde_json::from_str(&text)
            .with_context(|| format!("parse {}", path.display()))?;
        merge_json(&mut base, &loaded);
    } else {
        let machine = crate::probe::probe();
        base["machine"] = serde_json::to_value(&machine)?;
        base["profiles"] = serde_json::to_value(crate::probe::suggest_profiles(&machine))?;
        let cfg: Config = serde_json::from_value(base)?;
        save(&cfg)?;
        return Ok(cfg);
    }

    let mut cfg: Config = serde_json::from_value(base)?;
    let mut migrated = false;
    for (key, profile) in cfg.profiles.iter_mut() {
        if profile.goal.trim().is_empty() {
            profile.goal = default_goal(key).to_string();
            migrated = true;
        }
    }
    if migrated {
        save(&cfg)?;
    }
    if cfg.machine.cpu.is_empty() || cfg.machine.threads == 0 {
        cfg.machine = crate::probe::probe();
        save(&cfg)?;
    }
    Ok(cfg)
}

pub fn save(cfg: &Config) -> Result<()> {
    ensure_dirs()?;
    let path = config_path();
    let temp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(cfg)?;
    fs::write(&temp, text).with_context(|| format!("write {}", temp.display()))?;
    fs::rename(&temp, &path).with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

pub fn profile<'a>(cfg: &'a Config, key: &str) -> Option<&'a Profile> {
    cfg.profiles.get(key)
}

pub const PROFILE_KEYS: [&str; 3] = ["eco", "balanced", "performance"];

pub fn default_goal(key: &str) -> &'static str {
    match key {
        "eco" => "节能",
        "performance" => "高性能",
        _ => "均衡",
    }
}

pub fn profile_label(cfg: &Config, key: &str) -> String {
    cfg.profiles
        .get(key)
        .map(|p| p.label.clone())
        .unwrap_or_else(|| key.to_string())
}

pub fn parse_time(value: &Option<String>) -> Option<chrono::DateTime<chrono::Local>> {
    let value = value.as_ref()?;
    chrono::NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S")
        .ok()
        .and_then(|naive| naive.and_local_timezone(chrono::Local).single())
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|dt| dt.with_timezone(&chrono::Local))
        })
}

pub fn now_string() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

pub fn path_join(base: &Path, name: &str) -> PathBuf {
    base.join(name)
}
