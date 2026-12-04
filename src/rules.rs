use std::collections::HashSet;

use chrono::{DateTime, Local, NaiveTime, Timelike};

use crate::config::{self, Config, RuntimeState};

#[derive(Clone, Debug)]
pub struct Sample {
    pub cpu: f64,
    pub ac: bool,
    pub battery_percent: u8,
    pub idle_seconds: u64,
    pub processes: HashSet<String>,
    pub now: DateTime<Local>,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub profile: String,
    pub candidate: String,
    pub reason: String,
}

fn parse_hhmm(value: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(value.trim(), "%H:%M").ok()
}

pub fn matches_time_rule(start: &str, end: &str, now: DateTime<Local>) -> bool {
    let (Some(start), Some(end)) = (parse_hhmm(start), parse_hhmm(end)) else {
        return false;
    };
    let current = NaiveTime::from_hms_opt(now.hour(), now.minute(), now.second())
        .unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
    if start <= end {
        current >= start && current < end
    } else {
        current >= start || current < end
    }
}

fn profile_order(key: &str) -> u8 {
    match key {
        "eco" => 0,
        "balanced" => 1,
        "performance" => 2,
        _ => 1,
    }
}

pub fn resolve(cfg: &Config, state: &mut RuntimeState, sample: &Sample) -> Decision {
    let current = state.active_profile.clone();
    let bias = cfg.settings.bias.as_str();
    let load = sample.cpu;

    state.ewma = Some(match state.ewma {
        Some(value) => value * 0.6 + load * 0.4,
        None => load,
    });
    let ewma = state.ewma.unwrap_or(load);

    let paused_until = config::parse_time(&state.paused_until);
    if let Some(until) = paused_until {
        if until > sample.now {
            return Decision {
                profile: current.clone(),
                candidate: current,
                reason: "paused".to_string(),
            };
        }
    }

    let lock_until = config::parse_time(&state.manual_lock_until);
    if let Some(until) = lock_until {
        if until > sample.now {
            if let Some(locked) = state.locked_profile.clone() {
                return Decision {
                    profile: locked.clone(),
                    candidate: locked,
                    reason: "manual".to_string(),
                };
            }
        }
    }

    if !cfg.settings.auto {
        return Decision {
            profile: current.clone(),
            candidate: current,
            reason: "manual".to_string(),
        };
    }

    for rule in &cfg.rules.process_rules {
        if !rule.enabled {
            continue;
        }
        let name = rule
            .process
            .trim()
            .trim_end_matches(".exe")
            .to_lowercase();
        if !name.is_empty() && sample.processes.contains(&name) {
            return Decision {
                profile: rule.profile.clone(),
                candidate: rule.profile.clone(),
                reason: format!("process:{name}"),
            };
        }
    }

    let high = cfg.settings.high_cpu as f64;
    let low = cfg.settings.low_cpu as f64;
    let idle_for_eco = cfg.settings.idle_minutes_for_eco as f64 * 60.0;
    let is_idle = sample.idle_seconds as f64 >= idle_for_eco;

    let mut candidate = "balanced".to_string();
    let mut reason = "cpu-mid".to_string();

    if !sample.ac {
        if is_idle && ewma <= low + 8.0 {
            candidate = "eco".to_string();
        }
        reason = "battery".to_string();
    } else if ewma >= high && bias != "quiet" {
        candidate = "performance".to_string();
        reason = "cpu-high".to_string();
    } else if ewma <= low && is_idle {
        candidate = "eco".to_string();
        reason = "idle".to_string();
    }

    // 夜间/待机规则只在“确实空闲”时生效。用户一操作就回到均衡，
    // 避免夜里看视频或临时操作时还被压在低功耗方案上。
    let time_applies = is_idle && ewma <= low + 8.0;
    if time_applies && reason != "cpu-high" {
        for rule in &cfg.rules.time_rules {
            if !rule.enabled {
                continue;
            }
            if matches_time_rule(&rule.start, &rule.end, sample.now) {
                candidate = rule.profile.clone();
                reason = format!("time:{}", rule.id);
                break;
            }
        }
    }

    if candidate == current {
        state.promote_count = 0;
        state.demote_count = 0;
        return Decision {
            profile: current,
            candidate,
            reason,
        };
    }

    let is_promote = profile_order(&candidate) > profile_order(&current);
    if is_promote {
        state.promote_count += 1;
        state.demote_count = 0;
    } else {
        state.demote_count += 1;
        state.promote_count = 0;
    }

    let need = if is_promote {
        cfg.settings.promote_samples
    } else {
        cfg.settings.demote_samples
    };
    let count = if is_promote {
        state.promote_count
    } else {
        state.demote_count
    };
    if count < need {
        return Decision {
            profile: current.clone(),
            candidate,
            reason: "hysteresis".to_string(),
        };
    }

    if let Some(last_change) = config::parse_time(&state.last_change_at) {
        let elapsed = (sample.now - last_change).num_seconds();
        if elapsed >= 0 && elapsed < cfg.settings.min_dwell_seconds as i64 {
            return Decision {
                profile: current.clone(),
                candidate,
                reason: "dwell".to_string(),
            };
        }
    }

    Decision {
        profile: candidate.clone(),
        candidate,
        reason,
    }
}

pub fn reason_text(reason: &str) -> String {
    match reason {
        "" => "自动判断".to_string(),
        "manual" => "手动选择".to_string(),
        "paused" => "自动切换已暂停".to_string(),
        "startup" => "启动时恢复".to_string(),
        "ai" => "AI 调教已应用".to_string(),
        "cpu-high" => "CPU 负载较高".to_string(),
        "cpu-mid" => "负载适中".to_string(),
        "idle" => "电脑空闲，自动省电".to_string(),
        "battery" => "正在使用电池".to_string(),
        "hysteresis" => "正在观察负载".to_string(),
        "dwell" => "刚切换过，保持稳定".to_string(),
        other if other.starts_with("process:") => {
            format!("检测到程序 {}", &other[8..])
        }
        other if other.starts_with("time:") => "命中时间规则".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn base_config() -> Config {
        let mut cfg = Config::default();
        cfg.settings.auto = true;
        cfg.settings.bias = "quiet".to_string();
        cfg.settings.high_cpu = 55;
        cfg.settings.low_cpu = 18;
        cfg.settings.promote_samples = 3;
        cfg.settings.demote_samples = 8;
        cfg.settings.min_dwell_seconds = 0;
        cfg.settings.idle_minutes_for_eco = 8;
        cfg.rules.time_rules.clear();
        cfg.rules.process_rules.clear();
        cfg.state.last_change_at = Some(
            (Local::now() - chrono::Duration::minutes(10))
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string(),
        );
        cfg
    }

    fn state(active: &str) -> RuntimeState {
        RuntimeState {
            active_profile: active.to_string(),
            last_reason: "startup".to_string(),
            last_applied_at: None,
            last_change_at: Some(
                (Local::now() - chrono::Duration::minutes(10))
                    .format("%Y-%m-%dT%H:%M:%S")
                    .to_string(),
            ),
            manual_lock_until: None,
            locked_profile: None,
            paused_until: None,
            promote_count: 0,
            demote_count: 0,
            ewma: None,
        }
    }

    fn sample(cpu: f64, ac: bool, idle: u64) -> Sample {
        Sample {
            cpu,
            ac,
            battery_percent: 80,
            idle_seconds: idle,
            processes: HashSet::new(),
            now: Local::now(),
        }
    }

    #[test]
    fn quiet_bias_never_promotes_to_performance() {
        let cfg = base_config();
        let mut st = state("balanced");
        let mut decision = resolve(&cfg, &mut st, &sample(80.0, true, 0));
        for _ in 0..3 {
            decision = resolve(&cfg, &mut st, &sample(80.0, true, 0));
        }
        assert_eq!(decision.profile, "balanced");
    }

    #[test]
    fn smart_bias_promotes_after_three_samples() {
        let mut cfg = base_config();
        cfg.settings.bias = "smart".to_string();
        let mut st = state("balanced");
        let mut decision = resolve(&cfg, &mut st, &sample(80.0, true, 0));
        for _ in 0..2 {
            decision = resolve(&cfg, &mut st, &sample(80.0, true, 0));
        }
        assert_eq!(decision.profile, "performance");
        assert_eq!(decision.reason, "cpu-high");
    }

    #[test]
    fn idle_demotes_to_eco_after_eight_samples() {
        let cfg = base_config();
        let mut st = state("performance");
        let mut decision = resolve(&cfg, &mut st, &sample(5.0, true, 600));
        for _ in 0..7 {
            decision = resolve(&cfg, &mut st, &sample(5.0, true, 600));
        }
        assert_eq!(decision.profile, "eco");
    }

    #[test]
    fn battery_low_uses_eco() {
        let cfg = base_config();
        let mut st = state("balanced");
        let mut decision = resolve(&cfg, &mut st, &sample(5.0, false, 600));
        for _ in 0..7 {
            decision = resolve(&cfg, &mut st, &sample(5.0, false, 600));
        }
        assert_eq!(decision.profile, "eco");
    }

    #[test]
    fn battery_active_stays_balanced() {
        let cfg = base_config();
        let mut st = state("balanced");
        let decision = resolve(&cfg, &mut st, &sample(5.0, false, 0));
        assert_eq!(decision.profile, "balanced");
    }

    #[test]
    fn manual_lock_wins() {
        let cfg = base_config();
        let mut st = state("balanced");
        st.locked_profile = Some("eco".to_string());
        st.manual_lock_until = Some(
            (Local::now() + chrono::Duration::minutes(30))
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string(),
        );
        let decision = resolve(&cfg, &mut st, &sample(90.0, true, 0));
        assert_eq!(decision.profile, "eco");
        assert_eq!(decision.reason, "manual");
    }

    #[test]
    fn pause_keeps_current() {
        let cfg = base_config();
        let mut st = state("balanced");
        st.paused_until = Some(
            (Local::now() + chrono::Duration::minutes(30))
                .format("%Y-%m-%dT%H:%M:%S")
                .to_string(),
        );
        let decision = resolve(&cfg, &mut st, &sample(90.0, true, 0));
        assert_eq!(decision.profile, "balanced");
        assert_eq!(decision.reason, "paused");
    }

    #[test]
    fn process_rule_matches_without_exe_suffix() {
        let mut cfg = base_config();
        cfg.rules.process_rules.push(config::ProcessRule {
            process: "game.exe".to_string(),
            profile: "performance".to_string(),
            enabled: true,
        });
        let mut st = state("balanced");
        let mut s = sample(5.0, true, 0);
        s.processes.insert("game".to_string());
        let decision = resolve(&cfg, &mut st, &s);
        assert_eq!(decision.profile, "performance");
    }

    #[test]
    fn overnight_time_rule_applies() {
        let mut cfg = base_config();
        cfg.rules.time_rules.push(config::TimeRule {
            id: "night".to_string(),
            label: "night".to_string(),
            start: "23:00".to_string(),
            end: "08:00".to_string(),
            profile: "eco".to_string(),
            enabled: true,
        });
        let mut st = state("balanced");
        let night = Local.with_ymd_and_hms(2026, 1, 1, 23, 30, 0).unwrap();
        let mut s = sample(10.0, true, 600);
        s.now = night;
        let mut decision = resolve(&cfg, &mut st, &s);
        for _ in 0..7 {
            decision = resolve(&cfg, &mut st, &s);
        }
        assert_eq!(decision.profile, "eco");
        assert_eq!(decision.reason, "time:night");
    }

    #[test]
    fn active_at_night_stays_balanced() {
        let mut cfg = base_config();
        cfg.rules.time_rules.push(config::TimeRule {
            id: "night".to_string(),
            label: "night".to_string(),
            start: "23:00".to_string(),
            end: "08:00".to_string(),
            profile: "eco".to_string(),
            enabled: true,
        });
        let mut st = state("balanced");
        let night = Local.with_ymd_and_hms(2026, 1, 1, 23, 30, 0).unwrap();
        let mut s = sample(10.0, true, 0);
        s.now = night;
        let decision = resolve(&cfg, &mut st, &s);
        assert_eq!(decision.profile, "balanced");
    }

    #[test]
    fn same_day_window() {
        let day = Local.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap();
        assert!(matches_time_rule("08:00", "18:00", day));
        assert!(!matches_time_rule("23:00", "08:00", day));
    }
}
