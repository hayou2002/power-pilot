---
name: powerpilot-tuning
description: 用 AI 为 PowerPilot（电源管家）生成、校验并应用个性化电源调教方案。用户说风扇吵、想更省电、夜间安静、Codex 编译时别降频、按时间/程序自动切换，或要 AI 管理电源方案时使用。通过本地 JSON 协议和 CLI 操作，自动备份、可回滚，不上传数据。
---

# PowerPilot AI 调教

PowerPilot 把调教能力做成**本地 JSON 协议 + CLI**：

- `ai context`：导出机器、当前三套方案、规则和可调参数。
- `ai validate`：只校验，输出中文改动摘要和风险提示。
- `ai apply`：自动备份，写待应用队列，由已提权的后台引擎立即应用。
- `ai rollback`：恢复到上一版。

不要改 `%LOCALAPPDATA%\PowerPilot\config.json`，也不要用 `powercfg` 绕过它；否则后台状态会不同步。

## 找到 CLI

```powershell
$exe = Join-Path $env:LOCALAPPDATA 'PowerPilot\app\powerpilot.exe'
& $exe status
& $exe ai prompt
```

## 工作流

1. 读取上下文：

```powershell
& $exe ai context --out "$env:TEMP\powerpilot-context.json"
```

2. 先确认用户目标。用户已经说清楚时直接做，不要反复追问。

3. 写一个只包含改动的 JSON：

```json
{
  "schema": "powerpilot.tuning/1",
  "name": "quiet-night",
  "notes": "夜间安静，保留 Codex 长任务",
  "settings": {
    "bias": "quiet",
    "preventSleep": true,
    "keepAwake": true,
    "highCpu": 62,
    "idleMinutesForEco": 5
  },
  "profiles": {
    "eco": {
      "label": "夜间安静",
      "goal": "节能",
      "maxStateAc": 38,
      "maxStateDc": 35,
      "eppAc": 95,
      "coolingAc": 0
    },
    "balanced": {
      "goal": "均衡",
      "maxStateAc": 55,
      "maxStateDc": 45,
      "coolingAc": 0
    }
  },
  "rules": {
    "timeRules": [
      {
        "id": "night",
        "label": "夜间安静",
        "start": "23:00",
        "end": "08:00",
        "profile": "eco",
        "enabled": true
      }
    ]
  }
}
```

4. 校验并解释改动：

```powershell
& $exe ai validate "$env:TEMP\powerpilot-tune.json"
```

5. 用户确认后应用：

```powershell
& $exe ai apply "$env:TEMP\powerpilot-tune.json"
& $exe status
```

6. 不满意时回滚：

```powershell
& $exe ai rollback
```

## 调参原则

- **不关机、不睡眠**：除非用户明确要求，`preventSleep` 和 `keepAwake` 保持 `true`。
- **安静优先**：`bias = "quiet"`；`coolingAc/coolingDc = 0`（被动散热）；eco 的 `maxStateAc` 35–45，balanced 50–60。
- **Codex/编译要流畅**：balanced 的 `maxStateAc` 不低于 55；performance 保持 90–100，`boostModeAc` 3–4。
- **电池更省**：eco 的 `maxStateDc` 30–40，`eppDc` 95–100；balanced 的 `maxStateDc` 45–55。
- **别让阈值太窄**：`highCpu` 至少比 `lowCpu` 高 10，通常 low 15–25、high 55–70。
- **别频繁切**：`minDwellSeconds` 30–90，`promoteSamples` 3–5，`demoteSamples` 6–10。
- **时间规则**：夜间用 `23:00–08:00 → eco`；`id` 必须唯一。
- **程序规则**：进程名不带 `.exe` 也可以；只在用户明确要求时加。
- **风扇曲线不做**：只能控制 Windows 电源参数；风扇曲线属于厂商 EC，不要承诺能改。

## 字段边界

- 方案键只能是 `eco`、`balanced`、`performance`。
- `goal` 只能是 `节能`、`均衡`、`高性能`。
- `maxState*` 10–100；`minState*` 0–95 且必须小于 max。
- `boostMode*` 0–6；`epp*` 0–100；`cooling*` 0 被动 / 1 主动。
- 不允许写 `guid`、`state`、`machine`、`app`；这些由程序管理。
- 顶层只允许 `schema` / `version` / `name` / `notes` / `settings` / `profiles` / `rules`。

## 交付话术

应用后只报告三件事：

1. 改了什么（引用 `ai validate` 的摘要）。
2. 现在是什么方案、为什么。
3. 不满意时说“回滚”即可。

不要输出大段 JSON，也不要声称能直接控制风扇转速。
