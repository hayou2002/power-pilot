use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::config::{self, Config, ProcessRule, Profile, Settings, TimeRule, PROFILE_KEYS};

pub const TUNING_SCHEMA: &str = "powerpilot.tuning/1";

pub const SKILL_MD: &str = include_str!("../skills/powerpilot-tuning/SKILL.md");

pub fn connect_prompt() -> String {
    let exe = config::data_dir().join("app").join("powerpilot.exe");
    let skill = config::data_dir().join("ai").join("powerpilot-tuning.md");
    let exe = exe.display();
    let skill = skill.display();
    format!(
        r#"你是我的电源调教助手。PowerPilot（电源管家）已经安装并常驻后台。

先读取它的真实状态，不要猜参数：
  & "{exe}" ai context

需要字段说明时：
  & "{exe}" ai schema

工作方式：
1. 根据我的目标（安静、省电、Codex 编译不卡、夜间自动切换等）写一个 powerpilot.tuning/1 JSON，只写要改的字段。
2. 三套方案都可编辑；每个方案有 name/label、goal（节能/均衡/高性能）和参数。
3. 先校验，把改动用普通人能懂的话说清楚：
   & "{exe}" ai validate "$env:TEMP\powerpilot-tune.json"
4. 我确认后再应用；应用会自动备份：
   & "{exe}" ai apply "$env:TEMP\powerpilot-tune.json"
5. 不满意就回滚：
   & "{exe}" ai rollback

不要直接改 config.json，也不要用 powercfg 绕过它。不要承诺控制风扇转速；只能调 Windows 电源参数。
完整技能说明：{skill}
"#
    )
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TuningDoc {
    #[serde(default)]
    pub schema: Option<String>,
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub settings: Option<SettingsPatch>,
    #[serde(default)]
    pub profiles: Option<BTreeMap<String, ProfilePatch>>,
    #[serde(default)]
    pub rules: Option<RulesPatch>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub auto: Option<bool>,
    pub bias: Option<String>,
    pub keep_awake: Option<bool>,
    pub prevent_sleep: Option<bool>,
    pub apply_on_start: Option<bool>,
    pub start_minimized: Option<bool>,
    pub sample_seconds: Option<u32>,
    pub min_dwell_seconds: Option<u32>,
    pub promote_samples: Option<u32>,
    pub demote_samples: Option<u32>,
    pub high_cpu: Option<u32>,
    pub low_cpu: Option<u32>,
    pub idle_minutes_for_eco: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfilePatch {
    pub label: Option<String>,
    pub goal: Option<String>,
    pub plan_name: Option<String>,
    pub max_state_ac: Option<u32>,
    pub max_state_dc: Option<u32>,
    pub min_state_ac: Option<u32>,
    pub min_state_dc: Option<u32>,
    pub boost_mode_ac: Option<u32>,
    pub boost_mode_dc: Option<u32>,
    pub epp_ac: Option<u32>,
    pub epp_dc: Option<u32>,
    pub cooling_ac: Option<u32>,
    pub cooling_dc: Option<u32>,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RulesPatch {
    pub time_rules: Option<Vec<TimeRule>>,
    pub process_rules: Option<Vec<ProcessRule>>,
}

#[derive(Clone, Debug)]
pub struct TuningOutcome {
    pub name: String,
    pub config: Config,
    pub summary: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub id: String,
    pub name: String,
    pub ok: bool,
    pub message: String,
    pub at: String,
}

pub struct PendingApply {
    pub id: String,
    pub name: String,
    pub config: std::result::Result<Config, String>,
}

pub fn schema() -> serde_json::Value {
    json!({
        "schema": TUNING_SCHEMA,
        "purpose": "AI 生成的可审核电源调教片段。只写需要改的字段，其余保持当前值。",
        "topLevel": {
            "schema": "固定为 powerpilot.tuning/1",
            "name": "可选，方案名，用于备份文件",
            "notes": "可选，写给用户看的说明",
            "settings": "可选，自动规则与守护设置",
            "profiles": "可选，eco / balanced / performance 三套方案的参数补丁",
            "rules": "可选，时间规则与程序规则；提供哪个数组就整体替换哪个数组"
        },
        "settings": {
            "bias": ["quiet", "smart", "performance"],
            "sampleSeconds": "1-60，采样间隔",
            "minDwellSeconds": "10-600，切换后最短保持",
            "promoteSamples": "1-60，升档连续采样数",
            "demoteSamples": "1-60，降档连续采样数",
            "highCpu": "5-100，高负载阈值",
            "lowCpu": "1-90，低负载阈值，必须小于 highCpu",
            "idleMinutesForEco": "1-120，空闲多久切节能",
            "auto": "是否启用自动切换",
            "keepAwake": "是否保持唤醒",
            "preventSleep": "是否禁止睡眠；建议保持 true"
        },
        "profileFields": {
            "label": "方案名称，显示在界面和托盘",
            "goal": "目标效果：节能 / 均衡 / 高性能",
            "maxStateAc/maxStateDc": "10-100，CPU 最大性能百分比",
            "minStateAc/minStateDc": "0-95，CPU 最小性能百分比，必须小于 max",
            "boostModeAc/boostModeDc": "0-6，Windows 性能提升模式；0 关闭，1 开启，2 激进，3 高效开启，4 高效激进",
            "eppAc/eppDc": "0-100，能效偏好；越高越省电，越低越偏性能",
            "coolingAc/coolingDc": "0 被动散热（更安静），1 主动散热（更凉但更吵）",
            "description": "方案说明，写给用户看",
            "planName": "Windows 方案显示名"
        },
        "rules": {
            "timeRules": [{"id": "night", "label": "夜间安静", "start": "23:00", "end": "08:00", "profile": "eco", "enabled": true}],
            "processRules": [{"process": "game.exe", "profile": "performance", "enabled": true}]
        },
        "apply": "powerpilot ai apply <file|->；自动备份，后台引擎确认后生效"
    })
}

pub fn example_doc(cfg: &Config) -> String {
    serde_json::to_string_pretty(&json!({
        "schema": TUNING_SCHEMA,
        "name": "night-quiet",
        "notes": "夜间更安静，同时保留 Codex 长任务不中断。",
        "settings": {
            "bias": "quiet",
            "preventSleep": true,
            "keepAwake": true,
            "idleMinutesForEco": 5,
            "highCpu": cfg.settings.high_cpu.max(60)
        },
        "profiles": {
            "eco": {
                "maxStateAc": 38,
                "maxStateDc": 35,
                "boostModeAc": 0,
                "boostModeDc": 0,
                "eppAc": 95,
                "eppDc": 98,
                "coolingAc": 0,
                "coolingDc": 0,
                "description": "夜间和轻办公：风扇最安静，响应仍然够用。"
            },
            "balanced": {
                "maxStateAc": 55,
                "maxStateDc": 45,
                "coolingAc": 0,
                "coolingDc": 0
            }
        }
    }))
    .unwrap_or_else(|_| "{}".to_string())
}

pub fn context(cfg: &Config) -> serde_json::Value {
    json!({
        "schema": TUNING_SCHEMA,
        "generatedAt": config::now_string(),
        "app": {
            "name": cfg.app.display_name,
            "version": crate::VERSION,
            "dataDir": config::data_dir().display().to_string(),
            "cli": "powerpilot.exe ai <context|schema|validate|apply|backups|rollback>"
        },
        "howTo": [
            "读取 current 与 machine，按用户目标只改需要改的字段。",
            "写一个 JSON 调教片段，保存为 UTF-8 文件。",
            "先运行 powerpilot ai validate <file> 查看中文改动摘要。",
            "用户确认后运行 powerpilot ai apply <file>；会自动备份并交给后台引擎立即应用。",
            "如需撤销，运行 powerpilot ai rollback。"
        ],
        "machine": cfg.machine,
        "current": {
            "settings": cfg.settings,
            "profiles": cfg.profiles,
            "rules": cfg.rules,
            "state": {
                "activeProfile": cfg.state.active_profile,
                "lastReason": cfg.state.last_reason,
                "manualLockUntil": cfg.state.manual_lock_until,
                "pausedUntil": cfg.state.paused_until
            }
        },
        "knobs": schema(),
        "example": serde_json::from_str::<serde_json::Value>(&example_doc(cfg)).unwrap_or_else(|_| json!({}))
    })
}

pub fn parse_tuning(text: &str, base: &Config) -> Result<TuningOutcome> {
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        bail!("调教方案为空");
    }
    let doc: TuningDoc = serde_json::from_str(text).context("解析调教 JSON 失败")?;
    if let Some(schema) = doc.schema.as_deref() {
        if schema != TUNING_SCHEMA && schema != "1" {
            bail!("不支持的 schema：{schema}，应为 {TUNING_SCHEMA}");
        }
    }
    if let Some(version) = doc.version {
        if version != 1 {
            bail!("不支持的 version：{version}，应为 1");
        }
    }

    let mut next = base.clone();
    if let Some(patch) = doc.settings {
        apply_settings(&mut next.settings, &patch);
    }
    if let Some(profiles) = doc.profiles {
        for (key, patch) in profiles {
            if !PROFILE_KEYS.contains(&key.as_str()) {
                bail!("未知方案：{key}，只能是 eco / balanced / performance");
            }
            let profile = next
                .profiles
                .get_mut(&key)
                .with_context(|| format!("缺少方案 {key}"))?;
            apply_profile(profile, &patch);
        }
    }
    if let Some(rules) = doc.rules {
        if let Some(time_rules) = rules.time_rules {
            next.rules.time_rules = time_rules;
        }
        if let Some(process_rules) = rules.process_rules {
            next.rules.process_rules = process_rules;
        }
    }

    validate_config(&next)?;
    let summary = summarize(base, &next);
    let warnings = warnings(&next);
    let name = doc
        .name
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "ai-tuning".to_string());
    Ok(TuningOutcome {
        name,
        config: next,
        summary,
        warnings,
    })
}

fn apply_settings(settings: &mut Settings, patch: &SettingsPatch) {
    macro_rules! assign {
        ($($field:ident),* $(,)?) => {
            $(if let Some(value) = patch.$field.clone() { settings.$field = value; })*
        };
    }
    assign!(
        auto,
        bias,
        keep_awake,
        prevent_sleep,
        apply_on_start,
        start_minimized,
        sample_seconds,
        min_dwell_seconds,
        promote_samples,
        demote_samples,
        high_cpu,
        low_cpu,
        idle_minutes_for_eco
    );
}

fn apply_profile(profile: &mut Profile, patch: &ProfilePatch) {
    macro_rules! assign {
        ($($field:ident),* $(,)?) => {
            $(if let Some(value) = patch.$field.clone() { profile.$field = value; })*
        };
    }
    assign!(
        label,
        goal,
        plan_name,
        max_state_ac,
        max_state_dc,
        min_state_ac,
        min_state_dc,
        boost_mode_ac,
        boost_mode_dc,
        epp_ac,
        epp_dc,
        cooling_ac,
        cooling_dc,
        description
    );
}

fn check_range(name: &str, value: u32, low: u32, high: u32) -> Result<()> {
    if !(low..=high).contains(&value) {
        bail!("{name} 必须在 {low}-{high}，当前是 {value}");
    }
    Ok(())
}

fn check_profile(key: &str, profile: &Profile) -> Result<()> {
    let label = if profile.label.trim().is_empty() { key } else { &profile.label };
    check_range(&format!("{label}.maxStateAc"), profile.max_state_ac, 10, 100)?;
    check_range(&format!("{label}.maxStateDc"), profile.max_state_dc, 10, 100)?;
    check_range(&format!("{label}.minStateAc"), profile.min_state_ac, 0, 95)?;
    check_range(&format!("{label}.minStateDc"), profile.min_state_dc, 0, 95)?;
    if profile.min_state_ac >= profile.max_state_ac {
        bail!("{label}：minStateAc 必须小于 maxStateAc");
    }
    if profile.min_state_dc >= profile.max_state_dc {
        bail!("{label}：minStateDc 必须小于 maxStateDc");
    }
    check_range(&format!("{label}.boostModeAc"), profile.boost_mode_ac, 0, 6)?;
    check_range(&format!("{label}.boostModeDc"), profile.boost_mode_dc, 0, 6)?;
    check_range(&format!("{label}.eppAc"), profile.epp_ac, 0, 100)?;
    check_range(&format!("{label}.eppDc"), profile.epp_dc, 0, 100)?;
    check_range(&format!("{label}.coolingAc"), profile.cooling_ac, 0, 1)?;
    check_range(&format!("{label}.coolingDc"), profile.cooling_dc, 0, 1)?;
    if !profile.goal.trim().is_empty()
        && !matches!(profile.goal.as_str(), "节能" | "均衡" | "高性能")
    {
        bail!("{label}：goal 只能是 节能 / 均衡 / 高性能");
    }
    if profile.plan_name.trim().is_empty() {
        bail!("{label}：planName 不能为空");
    }
    Ok(())
}

pub fn validate_config(cfg: &Config) -> Result<()> {
    if !matches!(cfg.settings.bias.as_str(), "quiet" | "smart" | "performance") {
        bail!("settings.bias 只能是 quiet / smart / performance");
    }
    check_range("settings.sampleSeconds", cfg.settings.sample_seconds, 1, 60)?;
    check_range(
        "settings.minDwellSeconds",
        cfg.settings.min_dwell_seconds,
        10,
        600,
    )?;
    check_range("settings.promoteSamples", cfg.settings.promote_samples, 1, 60)?;
    check_range("settings.demoteSamples", cfg.settings.demote_samples, 1, 60)?;
    check_range("settings.highCpu", cfg.settings.high_cpu, 5, 100)?;
    check_range("settings.lowCpu", cfg.settings.low_cpu, 1, 90)?;
    if cfg.settings.high_cpu <= cfg.settings.low_cpu {
        bail!("settings.highCpu 必须大于 settings.lowCpu");
    }
    check_range(
        "settings.idleMinutesForEco",
        cfg.settings.idle_minutes_for_eco,
        1,
        120,
    )?;

    for key in PROFILE_KEYS {
        let profile = cfg
            .profiles
            .get(key)
            .with_context(|| format!("缺少方案 {key}"))?;
        check_profile(key, profile)?;
    }

    let mut ids = HashSet::new();
    for rule in &cfg.rules.time_rules {
        if rule.id.trim().is_empty() {
            bail!("时间规则 id 不能为空");
        }
        if !ids.insert(rule.id.clone()) {
            bail!("时间规则 id 重复：{}", rule.id);
        }
        if !valid_hhmm(&rule.start) || !valid_hhmm(&rule.end) {
            bail!("时间规则 {} 的时间必须是 HH:MM", rule.id);
        }
        if rule.start == rule.end {
            bail!("时间规则 {} 的开始和结束不能相同", rule.id);
        }
        if !PROFILE_KEYS.contains(&rule.profile.as_str()) {
            bail!("时间规则 {} 指向未知方案 {}", rule.id, rule.profile);
        }
    }
    for rule in &cfg.rules.process_rules {
        if rule.process.trim().is_empty() {
            bail!("程序规则的进程名不能为空");
        }
        if !PROFILE_KEYS.contains(&rule.profile.as_str()) {
            bail!("程序规则 {} 指向未知方案 {}", rule.process, rule.profile);
        }
    }
    Ok(())
}

fn valid_hhmm(value: &str) -> bool {
    chrono::NaiveTime::parse_from_str(value.trim(), "%H:%M").is_ok()
}

fn summarize(base: &Config, next: &Config) -> Vec<String> {
    let mut out = Vec::new();
    macro_rules! diff_setting {
        ($label:expr, $field:ident) => {
            if base.settings.$field != next.settings.$field {
                out.push(format!(
                    "{}: {} → {}",
                    $label, base.settings.$field, next.settings.$field
                ));
            }
        };
    }
    diff_setting!("自动切换", auto);
    diff_setting!("切换风格", bias);
    diff_setting!("保持唤醒", keep_awake);
    diff_setting!("禁止睡眠", prevent_sleep);
    diff_setting!("采样间隔", sample_seconds);
    diff_setting!("最短保持", min_dwell_seconds);
    diff_setting!("升档采样", promote_samples);
    diff_setting!("降档采样", demote_samples);
    diff_setting!("高负载阈值", high_cpu);
    diff_setting!("低负载阈值", low_cpu);
    diff_setting!("空闲切节能", idle_minutes_for_eco);

    for key in PROFILE_KEYS {
        let (Some(before), Some(after)) = (base.profiles.get(key), next.profiles.get(key)) else {
            continue;
        };
        let label = if before.label.trim().is_empty() { key } else { &before.label };
        let mut fields = Vec::new();
        macro_rules! diff_profile {
            ($field:ident) => {
                if before.$field != after.$field {
                    fields.push(format!("{} {}→{}", stringify!($field), before.$field, after.$field));
                }
            };
        }
        diff_profile!(max_state_ac);
        diff_profile!(max_state_dc);
        diff_profile!(min_state_ac);
        diff_profile!(min_state_dc);
        diff_profile!(boost_mode_ac);
        diff_profile!(boost_mode_dc);
        diff_profile!(epp_ac);
        diff_profile!(epp_dc);
        diff_profile!(cooling_ac);
        diff_profile!(cooling_dc);
        if before.label != after.label {
            fields.push(format!("label {}→{}", before.label, after.label));
        }
        if before.description != after.description {
            fields.push("description 已更新".to_string());
        }
        if !fields.is_empty() {
            out.push(format!("{label}: {}", fields.join("，")));
        }
    }

    if base.rules.time_rules.len() != next.rules.time_rules.len()
        || base
            .rules
            .time_rules
            .iter()
            .zip(next.rules.time_rules.iter())
            .any(|(a, b)| {
                a.id != b.id
                    || a.start != b.start
                    || a.end != b.end
                    || a.profile != b.profile
                    || a.enabled != b.enabled
            })
    {
        out.push(format!(
            "时间规则: {} 条 → {} 条",
            base.rules.time_rules.len(),
            next.rules.time_rules.len()
        ));
    }
    if base.rules.process_rules.len() != next.rules.process_rules.len()
        || base
            .rules
            .process_rules
            .iter()
            .zip(next.rules.process_rules.iter())
            .any(|(a, b)| {
                a.process != b.process || a.profile != b.profile || a.enabled != b.enabled
            })
    {
        out.push(format!(
            "程序规则: {} 条 → {} 条",
            base.rules.process_rules.len(),
            next.rules.process_rules.len()
        ));
    }
    if out.is_empty() {
        out.push("没有检测到实际修改".to_string());
    }
    out
}

fn warnings(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    if !cfg.settings.prevent_sleep {
        out.push("已关闭禁止睡眠，Codex 长任务可能被系统睡眠打断。".to_string());
    }
    if cfg.settings.high_cpu.saturating_sub(cfg.settings.low_cpu) < 10 {
        out.push("高低负载阈值差距小于 10%，可能在负载波动时频繁切换。".to_string());
    }
    if cfg.settings.min_dwell_seconds < 30 {
        out.push("最短保持低于 30 秒，方案切换可能偏频繁。".to_string());
    }
    if let Some(perf) = cfg.profiles.get("performance") {
        if perf.cooling_ac == 0 && perf.max_state_ac >= 90 {
            out.push("高性能方案使用被动散热且上限很高，持续满载时可能更热。".to_string());
        }
    }
    out
}

pub fn backup_dir() -> PathBuf {
    config::data_dir().join("tuning-backups")
}

fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "tuning".to_string()
    } else {
        out.chars().take(40).collect()
    }
}

pub fn backup_current(name: &str) -> Result<PathBuf> {
    let dir = backup_dir();
    fs::create_dir_all(&dir)?;
    let cfg = config::load_or_init()?;
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let path = dir.join(format!("{stamp}-{}.json", safe_name(name)));
    fs::write(&path, serde_json::to_string_pretty(&cfg)?)?;
    let mut files = list_backups()?;
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in files.into_iter().skip(20) {
        let _ = fs::remove_file(old);
    }
    Ok(path)
}

pub fn list_backups() -> Result<Vec<(String, PathBuf)>> {
    let dir = backup_dir();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().map(|x| x == "json").unwrap_or(false) {
            out.push((
                entry.file_name().to_string_lossy().to_string(),
                path,
            ));
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out)
}

pub fn latest_backup() -> Result<Option<PathBuf>> {
    Ok(list_backups()?.into_iter().next().map(|(_, path)| path))
}

pub fn read_config_file(path: &Path) -> Result<Config> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("读取 {}", path.display()))?;
    let cfg = serde_json::from_str::<Config>(&text)
        .with_context(|| format!("解析 {}", path.display()))?;
    validate_config(&cfg)?;
    Ok(cfg)
}

fn pending_config_path() -> PathBuf {
    config::data_dir().join("pending-tune.json")
}

fn pending_meta_path() -> PathBuf {
    config::data_dir().join("pending-tune.meta.json")
}

fn result_path() -> PathBuf {
    config::data_dir().join("tuning-result.json")
}

pub fn stage(config: &Config, name: &str) -> Result<String> {
    config::ensure_dirs()?;
    let id = Uuid::new_v4().simple().to_string();
    let tmp = pending_config_path().with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(config)?)?;
    fs::rename(&tmp, pending_config_path())?;
    fs::write(
        pending_meta_path(),
        serde_json::to_string_pretty(&json!({
            "id": id,
            "name": name,
            "at": config::now_string()
        }))?,
    )?;
    let _ = fs::remove_file(result_path());
    Ok(id)
}

pub fn take_pending() -> Option<PendingApply> {
    if !pending_config_path().exists() {
        return None;
    }
    let meta: serde_json::Value = fs::read_to_string(pending_meta_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({}));
    let id = meta
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let name = meta
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("tuning")
        .to_string();
    let config = fs::read_to_string(pending_config_path())
        .map_err(|err| err.to_string())
        .and_then(|text| {
            serde_json::from_str::<Config>(&text)
                .map_err(|err| format!("解析待应用配置失败：{err}"))
        })
        .and_then(|cfg| validate_config(&cfg).map(|_| cfg).map_err(|err| err.to_string()));
    let _ = fs::remove_file(pending_config_path());
    let _ = fs::remove_file(pending_meta_path());
    Some(PendingApply { id, name, config })
}

pub fn write_result(id: &str, name: &str, ok: bool, message: &str) {
    let result = ApplyResult {
        id: id.to_string(),
        name: name.to_string(),
        ok,
        message: message.to_string(),
        at: config::now_string(),
    };
    if let Ok(text) = serde_json::to_string_pretty(&result) {
        let _ = fs::write(result_path(), text);
    }
}

pub fn last_result() -> Option<ApplyResult> {
    fs::read_to_string(result_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

pub fn wait_result(id: &str, timeout: Duration) -> Option<ApplyResult> {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if let Some(result) = last_result() {
            if result.id == id {
                return Some(result);
            }
        }
        if started.elapsed() > Duration::from_secs(3) && !engine_alive() {
            return None;
        }
        thread::sleep(Duration::from_millis(200));
    }
    None
}

pub fn heartbeat_age_seconds() -> Option<i64> {
    let text = fs::read_to_string(config::heartbeat_path()).ok()?;
    let at = chrono::NaiveDateTime::parse_from_str(text.trim(), "%Y-%m-%dT%H:%M:%S").ok()?;
    let at = at.and_local_timezone(Local).single()?;
    Some((Local::now() - at).num_seconds())
}

pub fn engine_alive() -> bool {
    if heartbeat_age_seconds().map(|age| age >= 0 && age < 120).unwrap_or(false) {
        return true;
    }
    let pid = fs::read_to_string(config::pid_path())
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok());
    pid.map(crate::win::process_alive).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Config {
        Config::default()
    }

    #[test]
    fn partial_patch_merges_and_summarizes() {
        let doc = r#"{
            "schema": "powerpilot.tuning/1",
            "settings": { "highCpu": 62, "bias": "quiet" },
            "profiles": { "eco": { "maxStateAc": 38, "eppAc": 95 } }
        }"#;
        let outcome = parse_tuning(doc, &base()).unwrap();
        assert_eq!(outcome.config.settings.high_cpu, 62);
        assert_eq!(outcome.config.profiles["eco"].max_state_ac, 38);
        assert!(outcome.summary.iter().any(|line| line.contains("高负载阈值")));
    }

    #[test]
    fn rejects_min_above_max() {
        let doc = r#"{"profiles":{"balanced":{"minStateAc":80,"maxStateAc":50}}}"#;
        assert!(parse_tuning(doc, &base()).is_err());
    }

    #[test]
    fn rejects_unknown_field() {
        let doc = r#"{"profiles":{"eco":{"maxStateAc":50,"fanspeed":10}}}"#;
        assert!(parse_tuning(doc, &base()).is_err());
    }

    #[test]
    fn rejects_bad_time_rule() {
        let doc = r#"{"rules":{"timeRules":[{"id":"x","label":"x","start":"25:00","end":"08:00","profile":"eco","enabled":true}]}}"#;
        assert!(parse_tuning(doc, &base()).is_err());
    }

    #[test]
    fn rejects_unknown_profile() {
        let doc = r#"{"profiles":{"turbo":{"maxStateAc":80}}}"#;
        assert!(parse_tuning(doc, &base()).is_err());
    }
}
