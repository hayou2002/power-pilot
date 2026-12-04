use std::fs;
use anyhow::{bail, Context, Result};
use uuid::Uuid;

use crate::config::{self, Config, PROFILE_KEYS};
use crate::logging;

const SUB_PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
const SUB_SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const MAX_STATE: &str = "bc5038f7-23e0-4960-96da-33abaf5935ec";
const MIN_STATE: &str = "893dee8e-2bef-41e0-89c6-b55d0929964c";
const BOOST_MODE: &str = "be337238-0d82-4146-a960-4f3749d470c7";
const EPP: &str = "36687f9e-e3a5-4dbf-b1dc-15eb381c6863";
const COOLING: &str = "94d3a615-a899-4ac5-ae2b-e4d8f634367f";
const STANDBY: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";
const HIBERNATE: &str = "9d7815a6-7ee4-497e-8888-515a05f02364";
const UNATTEND_SLEEP: &str = "7bc4a2f9-d8fc-4469-b07b-33eb785aaca0";

fn powercfg(args: &[&str]) -> Result<String> {
    let output = crate::win::command("powercfg.exe")
        .args(args)
        .output()
        .with_context(|| format!("run powercfg {}", args.join(" ")))?;
    let mut text = crate::win::decode_console(&output.stdout);
    text.push_str(&crate::win::decode_console(&output.stderr));
    if !output.status.success() {
        bail!("powercfg {} failed: {}", args.join(" "), text.trim());
    }
    Ok(text)
}

fn powercfg_ignored(args: &[&str]) -> String {
    match crate::win::command("powercfg.exe").args(args).output() {
        Ok(output) => {
            let mut text = crate::win::decode_console(&output.stdout);
            text.push_str(&crate::win::decode_console(&output.stderr));
            text
        }
        Err(_) => String::new(),
    }
}

pub fn plan_list() -> String {
    powercfg_ignored(&["/list"])
}

pub fn find_guid(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_hexdigit() || c == '-')) {
        if token.len() == 36 && token.chars().filter(|&c| c == '-').count() == 4 {
            return Some(token.to_string());
        }
    }
    None
}

fn set_index(guid: &str, subgroup: &str, setting: &str, ac: bool, value: u32) -> Result<()> {
    let command = if ac {
        "/setacvalueindex"
    } else {
        "/setdcvalueindex"
    };
    let value = value.to_string();
    powercfg(&[command, guid, subgroup, setting, &value])?;
    Ok(())
}

fn apply_profile_values(
    guid: &str,
    profile: &config::Profile,
    old: Option<&config::Profile>,
    prevent_sleep: bool,
    sleep_changed: bool,
) -> Result<()> {
    macro_rules! set_if_changed {
        ($field:ident, $setting:expr, $ac:expr, $value:expr) => {
            if old.map(|p| p.$field != $value).unwrap_or(true) {
                set_index(guid, SUB_PROCESSOR, $setting, $ac, $value)?;
            }
        };
    }
    set_if_changed!(max_state_ac, MAX_STATE, true, profile.max_state_ac);
    set_if_changed!(max_state_dc, MAX_STATE, false, profile.max_state_dc);
    set_if_changed!(min_state_ac, MIN_STATE, true, profile.min_state_ac);
    set_if_changed!(min_state_dc, MIN_STATE, false, profile.min_state_dc);
    set_if_changed!(boost_mode_ac, BOOST_MODE, true, profile.boost_mode_ac);
    set_if_changed!(boost_mode_dc, BOOST_MODE, false, profile.boost_mode_dc);
    set_if_changed!(epp_ac, EPP, true, profile.epp_ac);
    set_if_changed!(epp_dc, EPP, false, profile.epp_dc);
    if old.map(|p| p.cooling_ac != profile.cooling_ac).unwrap_or(true) {
        let _ = set_index(guid, SUB_PROCESSOR, COOLING, true, profile.cooling_ac);
    }
    if old.map(|p| p.cooling_dc != profile.cooling_dc).unwrap_or(true) {
        let _ = set_index(guid, SUB_PROCESSOR, COOLING, false, profile.cooling_dc);
    }
    if sleep_changed {
        let standby = if prevent_sleep { 0 } else { 30 };
        let hibernate = if prevent_sleep { 0 } else { 180 };
        set_index(guid, SUB_SLEEP, STANDBY, true, standby)?;
        set_index(guid, SUB_SLEEP, STANDBY, false, standby)?;
        set_index(guid, SUB_SLEEP, HIBERNATE, true, hibernate)?;
        set_index(guid, SUB_SLEEP, HIBERNATE, false, hibernate)?;
        set_index(guid, SUB_SLEEP, UNATTEND_SLEEP, true, 0)?;
        set_index(guid, SUB_SLEEP, UNATTEND_SLEEP, false, 0)?;
    }
    Ok(())
}

pub fn ensure_plan(cfg: &mut Config, key: &str, force: bool) -> Result<()> {
    let list = plan_list();
    ensure_plan_with_list(cfg, key, force, &list)
}

fn ensure_plan_with_list(
    cfg: &mut Config,
    key: &str,
    force: bool,
    list: &str,
) -> Result<()> {
    let prevent_sleep = cfg.settings.prevent_sleep;
    let profile = cfg
        .profiles
        .get_mut(key)
        .with_context(|| format!("unknown profile {key}"))?;
    if profile.guid.is_empty() {
        profile.guid = Uuid::new_v4().to_string();
    }
    let guid = profile.guid.clone();
    let exists = list.contains(&guid);
    if !exists {
        powercfg(&["/duplicatescheme", "SCHEME_BALANCED", &guid])?;
        logging::info("plan", &format!("created {key} ({guid})"));
    }
    if force || !exists {
        let _ = powercfg_ignored(&["/changename", &guid, &profile.plan_name]);
        apply_profile_values(&guid, profile, None, prevent_sleep, true)?;
        logging::info("plan", &format!("settings applied to {key}"));
    }
    Ok(())
}

fn ensure_plan_against(
    cfg: &mut Config,
    key: &str,
    old: &config::Profile,
    list: &str,
) -> Result<()> {
    let prevent_sleep = cfg.settings.prevent_sleep;
    let profile = cfg
        .profiles
        .get_mut(key)
        .with_context(|| format!("unknown profile {key}"))?;
    if profile.guid.is_empty() {
        profile.guid = Uuid::new_v4().to_string();
    }
    let guid = profile.guid.clone();
    let exists = list.contains(&guid);
    if !exists {
        powercfg(&["/duplicatescheme", "SCHEME_BALANCED", &guid])?;
        logging::info("plan", &format!("created {key} ({guid})"));
    }
    if !exists || old.plan_name != profile.plan_name {
        let _ = powercfg_ignored(&["/changename", &guid, &profile.plan_name]);
    }
    apply_profile_values(&guid, profile, if exists { Some(old) } else { None }, prevent_sleep, !exists)?;
    logging::info("plan", &format!("settings applied to {key}"));
    Ok(())
}

pub fn ensure_all(cfg: &mut Config, force: bool) -> Result<()> {
    let list = plan_list();
    for key in PROFILE_KEYS {
        ensure_plan_with_list(cfg, key, force, &list)?;
    }
    Ok(())
}

pub fn ensure_changed(old: &Config, next: &mut Config) -> Result<()> {
    if old.settings.prevent_sleep != next.settings.prevent_sleep {
        return ensure_all(next, true);
    }
    let list = plan_list();
    for key in PROFILE_KEYS {
        let (Some(before), Some(after)) = (old.profiles.get(key), next.profiles.get(key)) else {
            ensure_plan_with_list(next, key, true, &list)?;
            continue;
        };
        if before != after {
            ensure_plan_against(next, key, before, &list)?;
        }
    }
    Ok(())
}

pub fn activate(cfg: &Config, key: &str) -> Result<()> {
    let profile = cfg
        .profiles
        .get(key)
        .with_context(|| format!("unknown profile {key}"))?;
    let guid = if profile.guid.is_empty() {
        bail!("profile {key} has no plan GUID");
    } else {
        profile.guid.clone()
    };
    powercfg(&["/setactive", &guid])?;
    logging::info("switch", &format!("{key}"));
    Ok(())
}

pub fn set_no_sleep(enabled: bool) {
    let standby = if enabled { "0" } else { "30" };
    let hibernate = if enabled { "0" } else { "180" };
    for (mode, value) in [("standby-timeout-ac", standby), ("standby-timeout-dc", standby)] {
        powercfg_ignored(&["/change", mode, value]);
    }
    for (mode, value) in [
        ("hibernate-timeout-ac", hibernate),
        ("hibernate-timeout-dc", hibernate),
    ] {
        powercfg_ignored(&["/change", mode, value]);
    }
    logging::info("sleep", &format!("preventSleep={enabled}"));
}

pub fn export_all(cfg: &mut Config) -> Result<Vec<String>> {
    ensure_all(cfg, true)?;
    let mut paths = Vec::new();
    for key in PROFILE_KEYS {
        let profile = cfg.profiles.get(key).context("missing profile")?;
        let path = config::plans_dir().join(format!("{key}.pow"));
        powercfg(&[
            "/export",
            &path.to_string_lossy(),
            &profile.guid,
        ])?;
        paths.push(path.to_string_lossy().to_string());
    }
    let meta = serde_json::json!({
        "exportedAt": config::now_string(),
        "machine": cfg.machine,
        "profiles": cfg.profiles
    });
    fs::write(
        config::plans_dir().join("profiles.json"),
        serde_json::to_string_pretty(&meta)?,
    )?;
    logging::info("export", "plans exported");
    Ok(paths)
}

pub fn import_plan(cfg: &mut Config, path: &str, key: &str) -> Result<String> {
    let output = powercfg(&["/import", path])?;
    let guid = find_guid(&output).context("cannot find imported GUID")?;
    let profile = cfg
        .profiles
        .get_mut(key)
        .with_context(|| format!("unknown profile {key}"))?;
    profile.guid = guid.clone();
    let _ = powercfg_ignored(&["/changename", &guid, &profile.plan_name]);
    config::save(cfg)?;
    activate(cfg, key)?;
    logging::info("import", &format!("{key} <- {path}"));
    Ok(guid)
}
