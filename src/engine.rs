use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::Local;

use crate::config::{self, Config, PROFILE_KEYS};
use crate::power;
use crate::rules::{self, Sample};
use crate::win;

#[derive(Clone)]
pub struct Snapshot {
    pub config: Config,
    pub cpu: f64,
    pub ac: bool,
    pub battery: u8,
    pub reason: String,
    pub recent: Vec<String>,
    pub last_error: Option<String>,
}

impl Snapshot {
    fn new(config: Config) -> Self {
        Self {
            reason: config.state.last_reason.clone(),
            config,
            cpu: 0.0,
            ac: true,
            battery: 100,
            recent: Vec::new(),
            last_error: None,
        }
    }
}

pub enum Command {
    SetProfile { key: String, minutes: u32 },
    ClearManual,
    SetAuto(bool),
    SetKeepAwake(bool),
    SetPreventSleep(bool),
    Pause(u32),
    ApplyConfig(Box<Config>),
    Recalibrate(Sender<Result<(), String>>),
    Export(Sender<Result<Vec<String>, String>>),
    Import {
        path: String,
        key: String,
        reply: Sender<Result<String, String>>,
    },
    Shutdown,
}

pub struct EngineHandle {
    shared: Arc<Mutex<Snapshot>>,
    tx: Sender<Command>,
    join: Option<JoinHandle<()>>,
}

impl EngineHandle {
    pub fn start(initial: Config) -> Result<Self> {
        let shared = Arc::new(Mutex::new(Snapshot::new(initial.clone())));
        let (tx, rx) = mpsc::channel();
        let thread_shared = Arc::clone(&shared);
        let join = thread::spawn(move || run_engine(initial, rx, thread_shared));
        Ok(Self {
            shared,
            tx,
            join: Some(join),
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared
            .lock()
            .map(|s| s.clone())
            .unwrap_or_else(|_| Snapshot::new(Config::default()))
    }

    pub fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    pub fn stop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

fn push_recent(recent: &mut VecDeque<String>, text: String) {
    recent.push_front(text);
    while recent.len() > 20 {
        recent.pop_back();
    }
}

fn run_engine(mut cfg: Config, rx: Receiver<Command>, shared: Arc<Mutex<Snapshot>>) {
    let mut prev_cpu = None;
    let mut recent: VecDeque<String> = VecDeque::new();
    let mut last_error: Option<String> = None;
    let mut last_tick = Instant::now() - Duration::from_secs(60);
    let mut next_plan_retry = Instant::now();
    let mut next_tune_check = Instant::now();

    if let Err(err) = power::ensure_all(&mut cfg, false) {
        last_error = Some(err.to_string());
        crate::logging::error("engine", &err.to_string());
        next_plan_retry = Instant::now() + Duration::from_secs(60);
    }
    if cfg.settings.prevent_sleep {
        power::set_no_sleep(true);
    }
    if cfg.settings.apply_on_start {
        if let Err(err) = power::activate(&cfg, &cfg.state.active_profile) {
            last_error = Some(err.to_string());
            crate::logging::error("engine", &err.to_string());
        }
    }
    let _ = config::save(&cfg);

    loop {
        if next_tune_check.elapsed() >= Duration::from_millis(400) {
            next_tune_check = Instant::now();
            if let Some(pending) = crate::ai::take_pending() {
                let _ = std::fs::write(
                    config::heartbeat_path(),
                    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
                );
                match pending.config {
                    Ok(mut next) => {
                        let old = cfg.clone();
                        next.state = cfg.state.clone();
                        let result = power::ensure_changed(&old, &mut next)
                            .and_then(|_| power::activate(&next, &next.state.active_profile));
                        match result {
                            Ok(()) => {
                                next.state.last_reason = "ai".to_string();
                                next.state.last_applied_at = Some(config::now_string());
                                cfg = next;
                                power::set_no_sleep(cfg.settings.prevent_sleep);
                                win::set_keep_awake(cfg.settings.keep_awake);
                                let _ = config::save(&cfg);
                                last_error = None;
                                crate::ai::write_result(
                                    &pending.id,
                                    &pending.name,
                                    true,
                                    "AI 调教已应用",
                                );
                                push_recent(
                                    &mut recent,
                                    format!("AI 调教已应用：{}", pending.name),
                                );
                            }
                            Err(err) => {
                                last_error = Some(err.to_string());
                                crate::logging::error("ai", &err.to_string());
                                crate::ai::write_result(
                                    &pending.id,
                                    &pending.name,
                                    false,
                                    &format!("应用失败：{err}"),
                                );
                            }
                        }
                    }
                    Err(err) => {
                        crate::logging::error("ai", &err);
                        crate::ai::write_result(&pending.id, &pending.name, false, &err);
                    }
                }
                let _ = std::fs::write(
                    config::heartbeat_path(),
                    Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
                );
                let _ = std::fs::write(config::pid_path(), std::process::id().to_string());
            }
        }

        while let Ok(command) = rx.try_recv() {
            match command {
                Command::Shutdown => {
                    update_shared(&shared, &cfg, 0.0, true, 100, &cfg.state.last_reason, &recent, &last_error);
                    return;
                }
                Command::SetProfile { key, minutes } => {
                    cfg.state.locked_profile = Some(key.clone());
                    cfg.state.manual_lock_until = Some(
                        (Local::now() + chrono::Duration::minutes(minutes as i64))
                            .format("%Y-%m-%dT%H:%M:%S")
                            .to_string(),
                    );
                    cfg.state.paused_until = None;
                    if let Err(err) = power::ensure_plan(&mut cfg, &key, false)
                        .and_then(|_| power::activate(&cfg, &key))
                    {
                        last_error = Some(err.to_string());
                        crate::logging::error("command", &err.to_string());
                    } else {
                        cfg.state.active_profile = key.clone();
                        cfg.state.last_reason = "manual".to_string();
                        cfg.state.last_applied_at = Some(config::now_string());
                        cfg.state.last_change_at = Some(config::now_string());
                        cfg.state.promote_count = 0;
                        cfg.state.demote_count = 0;
                        push_recent(&mut recent, format!("手动切换到 {}", config::profile_label(&cfg, &key)));
                        let _ = config::save(&cfg);
                    }
                }
                Command::ClearManual => {
                    cfg.state.manual_lock_until = None;
                    cfg.state.locked_profile = None;
                    let _ = config::save(&cfg);
                }
                Command::SetAuto(enabled) => {
                    cfg.settings.auto = enabled;
                    let _ = config::save(&cfg);
                }
                Command::SetKeepAwake(enabled) => {
                    cfg.settings.keep_awake = enabled;
                    win::set_keep_awake(enabled);
                    let _ = config::save(&cfg);
                }
                Command::SetPreventSleep(enabled) => {
                    cfg.settings.prevent_sleep = enabled;
                    power::set_no_sleep(enabled);
                    if let Err(err) = power::ensure_all(&mut cfg, true) {
                        last_error = Some(err.to_string());
                    }
                    let _ = config::save(&cfg);
                }
                Command::Pause(minutes) => {
                    cfg.state.paused_until = if minutes == 0 {
                        None
                    } else {
                        Some(
                            (Local::now() + chrono::Duration::minutes(minutes as i64))
                                .format("%Y-%m-%dT%H:%M:%S")
                                .to_string(),
                        )
                    };
                    let _ = config::save(&cfg);
                }
                Command::ApplyConfig(next) => {
                    let old = cfg.clone();
                    cfg = *next;
                    if let Err(err) = power::ensure_changed(&old, &mut cfg)
                        .and_then(|_| power::activate(&cfg, &cfg.state.active_profile))
                    {
                        last_error = Some(err.to_string());
                    } else {
                        last_error = None;
                    }
                    power::set_no_sleep(cfg.settings.prevent_sleep);
                    win::set_keep_awake(cfg.settings.keep_awake);
                    let _ = config::save(&cfg);
                }
                Command::Recalibrate(reply) => {
                    let machine = crate::probe::probe();
                    let suggested = crate::probe::suggest_profiles(&machine);
                    for key in PROFILE_KEYS {
                        if let (Some(slot), Some(new)) = (cfg.profiles.get_mut(key), suggested.get(key)) {
                            let guid = slot.guid.clone();
                            *slot = new.clone();
                            slot.guid = guid;
                        }
                    }
                    cfg.machine = machine;
                    let result = power::ensure_all(&mut cfg, true)
                        .and_then(|_| power::activate(&cfg, &cfg.state.active_profile))
                        .map_err(|e| e.to_string());
                    let _ = config::save(&cfg);
                    let _ = reply.send(result);
                }
                Command::Export(reply) => {
                    let result = power::export_all(&mut cfg).map_err(|e| e.to_string());
                    let _ = reply.send(result);
                }
                Command::Import { path, key, reply } => {
                    let result = power::import_plan(&mut cfg, &path, &key)
                        .map_err(|e| e.to_string());
                    let _ = reply.send(result);
                }
            }
        }

        let interval = Duration::from_secs(cfg.settings.sample_seconds.max(1) as u64);
        if last_tick.elapsed() >= interval {
            last_tick = Instant::now();
            let status = win::power_status();
            let cpu = win::cpu_load_percent(&mut prev_cpu);
            let sample = Sample {
                cpu,
                ac: status.ac,
                battery_percent: status.battery_percent,
                idle_seconds: win::idle_seconds(),
                processes: win::running_processes(),
                now: Local::now(),
            };

            let mut state = cfg.state.clone();
            let decision = rules::resolve(&cfg, &mut state, &sample);
            cfg.state = state;
            if decision.profile != cfg.state.active_profile && Instant::now() >= next_plan_retry {
                if let Err(err) = power::ensure_plan(&mut cfg, &decision.profile, false)
                    .and_then(|_| power::activate(&cfg, &decision.profile))
                {
                    last_error = Some(err.to_string());
                    crate::logging::error("auto", &err.to_string());
                    next_plan_retry = Instant::now() + Duration::from_secs(60);
                } else {
                    cfg.state.active_profile = decision.profile.clone();
                    cfg.state.last_reason = decision.reason.clone();
                    cfg.state.last_applied_at = Some(config::now_string());
                    cfg.state.last_change_at = Some(config::now_string());
                    cfg.state.promote_count = 0;
                    cfg.state.demote_count = 0;
                    last_error = None;
                    push_recent(
                        &mut recent,
                        format!(
                            "自动切换到 {}（{}）",
                            config::profile_label(&cfg, &decision.profile),
                            rules::reason_text(&decision.reason)
                        ),
                    );
                    let _ = config::save(&cfg);
                }
            } else if decision.reason != "hysteresis" && decision.reason != "dwell" {
                cfg.state.last_reason = decision.reason.clone();
            }

            if let Some(until) = config::parse_time(&cfg.state.manual_lock_until) {
                if until <= Local::now() {
                    cfg.state.manual_lock_until = None;
                    cfg.state.locked_profile = None;
                }
            }
            if let Some(until) = config::parse_time(&cfg.state.paused_until) {
                if until <= Local::now() {
                    cfg.state.paused_until = None;
                }
            }

            win::set_keep_awake(cfg.settings.keep_awake);

            let _ = std::fs::write(
                config::heartbeat_path(),
                Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
            );
            let _ = std::fs::write(config::pid_path(), std::process::id().to_string());

            update_shared(
                &shared,
                &cfg,
                cpu,
                status.ac,
                status.battery_percent,
                &cfg.state.last_reason,
                &recent,
                &last_error,
            );
        }

        thread::sleep(Duration::from_millis(200));
    }
}

#[allow(clippy::too_many_arguments)]
fn update_shared(
    shared: &Arc<Mutex<Snapshot>>,
    cfg: &Config,
    cpu: f64,
    ac: bool,
    battery: u8,
    reason: &str,
    recent: &VecDeque<String>,
    last_error: &Option<String>,
) {
    if let Ok(mut snapshot) = shared.lock() {
        snapshot.config = cfg.clone();
        snapshot.cpu = cpu;
        snapshot.ac = ac;
        snapshot.battery = battery;
        snapshot.reason = reason.to_string();
        snapshot.recent = recent.iter().cloned().collect();
        snapshot.last_error = last_error.clone();
    }
}
