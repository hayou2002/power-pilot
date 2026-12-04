use std::collections::BTreeMap;

use crate::config::{Machine, Profile};
use crate::win;

pub fn probe() -> Machine {
    let threads = win::logical_processors();
    let cores = if threads > 1 && threads % 2 == 0 {
        threads / 2
    } else {
        threads
    };
    let power = win::power_status();
    Machine {
        cpu: win::cpu_name(),
        cores,
        threads,
        base_mhz: 0,
        gpu: String::new(),
        ram_gb: win::total_memory_gb(),
        model: win::system_model(),
        vendor: win::system_vendor(),
        has_battery: power.has_battery,
        windows: win::windows_name(),
    }
}

pub fn suggest_profiles(machine: &Machine) -> BTreeMap<String, Profile> {
    let threads = if machine.threads > 0 {
        machine.threads as i32
    } else {
        8
    };
    let eco_ac = if threads >= 24 {
        50
    } else if threads >= 12 {
        45
    } else {
        40
    };
    let eco_dc = (eco_ac - 5).max(30);

    let mut profiles = BTreeMap::new();
    profiles.insert(
        "eco".to_string(),
        Profile {
            label: "待机".to_string(),
            goal: "节能".to_string(),
            plan_name: "PowerPilot Eco".to_string(),
            guid: String::new(),
            max_state_ac: eco_ac,
            max_state_dc: eco_dc,
            min_state_ac: 5,
            min_state_dc: 5,
            boost_mode_ac: 0,
            boost_mode_dc: 0,
            epp_ac: 95,
            epp_dc: 98,
            cooling_ac: 0,
            cooling_dc: 0,
            description: "夜间睡觉或长时间不操作时使用；风扇最安静，低功耗运行。".to_string(),
        },
    );
    profiles.insert(
        "balanced".to_string(),
        Profile {
            label: "均衡".to_string(),
            goal: "均衡".to_string(),
            plan_name: "PowerPilot Balanced".to_string(),
            guid: String::new(),
            max_state_ac: 100,
            max_state_dc: 100,
            min_state_ac: 5,
            min_state_dc: 5,
            boost_mode_ac: 1,
            boost_mode_dc: 1,
            epp_ac: 50,
            epp_dc: 50,
            cooling_ac: 1,
            cooling_dc: 0,
            description: "Windows 默认均衡：不限制 CPU，睿频开启；操作时保持顺滑。".to_string(),
        },
    );
    profiles.insert(
        "performance".to_string(),
        Profile {
            label: "高性能（暂不使用）".to_string(),
            goal: "高性能".to_string(),
            plan_name: "PowerPilot Performance".to_string(),
            guid: String::new(),
            max_state_ac: 100,
            max_state_dc: 100,
            min_state_ac: 5,
            min_state_dc: 5,
            boost_mode_ac: 3,
            boost_mode_dc: 2,
            epp_ac: 0,
            epp_dc: 30,
            cooling_ac: 1,
            cooling_dc: 1,
            description: "暂时不用；需要满载时再手动切换。".to_string(),
        },
    );
    profiles
}
