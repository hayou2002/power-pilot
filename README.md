<p align="center">
  <img src="./assets/readme/hero.svg" width="100%"
       alt="PowerPilot 电源管家：白天顺滑，夜间待机，保持 Codex 后台任务">
</p>

<p align="center">
  Windows 笔记本电源管家 · 待机 / 均衡 / 高性能 · 保持 Codex 与 Codex Host 运行
</p>

## 现在能做什么

- **待机 / 均衡 / 高性能三档目标**：均衡按 Windows 默认思路，不限制 CPU 并开启睿频；待机压低功耗；高性能暂时保留手动使用。
- **自动模式**：安静优先 / 智能平衡 / 性能优先三种风格；带滞回和最短保持，避免方案来回跳。
- **时间规则**：例如 23:00–08:00 自动待机，但只在电脑确实空闲时生效。
- **程序规则**：打开指定程序时切到对应方案（进程名可不带 `.exe`）。
- **不关机、不睡眠**：保持唤醒 + 禁止睡眠/休眠；Codex 后台任务不中断。
- **开机自启 + 保活**：登录后自动启动；看门狗每 5 分钟检查，进程退出会拉起。
- **方案文件**：导出 Windows 原生 `.pow` + `profiles.json`，可备份、导入、交给 AI 对照。
- **AI 调教接口**：本地 JSON 协议 + CLI，AI 可以读取机器与当前参数、写只含改动的方案、校验后应用，自动备份可回滚。
- **右侧托盘菜单**：快速切方案、锁定 30/60/120 分钟、暂停自动、打开设置。

## 安装

1. 解压到任意目录（不要放在需要管理员权限才能读的目录）。
2. 双击 `PowerPilot-Setup.exe`，按向导完成安装；UAC 提示时选择“是”。
3. 安装完成后会：
   - 复制程序到 `%LOCALAPPDATA%\PowerPilot\app\`
   - 创建 `PowerPilot` 开机自启任务（最高权限）
   - 注册到 Windows“应用和功能”，可从开始菜单或桌面启动、卸载
   - 创建 `PowerPilot-Watchdog` 看门狗任务（每 5 分钟）
   - 在开始菜单创建 `PowerPilot` 文件夹（启动、卸载、AI 连接说明）
   - 启动托盘程序并打开一次设置窗口

首次启动会探测硬件、创建 `PowerPilot Eco / Balanced / Performance` 三个电源方案，并进入默认的「均衡」。

## 使用

- **概览**：当前方案、原因、CPU、最近切换；三个快捷按钮 + 四个开关。
- **方案**：待机 / 均衡 / 高性能是目标；每档下是一套可编辑方案，可改名称、参数并立即应用。
- **自动规则**：高/低负载阈值、切换风格、最短保持、空闲多久切待机。
- **场景与时间**：时间段规则、程序规则。
- **方案文件**：导出全部方案、导入 `.pow`、打开方案目录。
- **AI 调教**：复制上下文给 Codex，或用命令行生成/校验/应用方案；界面内可直接粘贴 JSON 应用，失败一键恢复。
- **托盘**：左键/双击打开设置；右键切换方案、锁定、暂停、退出。

关闭设置窗口只是隐藏到托盘，不会退出；要退出请用托盘菜单「退出」。

## AI 调教

PowerPilot 不接云端，也不让 AI 直接改注册表。AI 只写一份 JSON 调教片段，程序负责校验、备份、提权应用：

安装完成后，把这条命令的输出整段发给 Codex，它就知道怎么连接和管理：

```powershell
& "$env:LOCALAPPDATA\PowerPilot\app\powerpilot.exe" ai prompt
```

安装器也会把技能文件写到 `%LOCALAPPDATA%\PowerPilot\ai\`；如果本机已有 `.codex/skills`、`.agents/skills` 或 `.claude/skills`，会同步安装 `powerpilot-tuning`。

```powershell
powerpilot.exe ai context --out context.json   # 给 AI 看机器和当前参数
powerpilot.exe ai validate plan.json           # 只校验，列出改了什么
powerpilot.exe ai apply plan.json              # 备份后交给后台引擎应用
powerpilot.exe ai backups                      # 查看历史备份
powerpilot.exe ai rollback                     # 恢复上一版
```

JSON 只写要改的字段，未写的保持当前值。方案键固定为 `eco / balanced / performance`；`guid`、`state`、`machine` 不允许 AI 修改。

Codex 技能会安装到 `%USERPROFILE%\.agents\skills\powerpilot-tuning\SKILL.md`（如果目录存在）。直接对 Codex 说“帮我把夜间调安静一点”或“Codex 编译时别降频”，它会读上下文、生成方案、先校验再应用。

## 命令行

```powershell
powerpilot.exe status
powerpilot.exe probe
powerpilot.exe set eco
powerpilot.exe auto off
powerpilot.exe lock 60
powerpilot.exe unlock
powerpilot.exe pause 60
powerpilot.exe export
powerpilot.exe probe-export
powerpilot.exe ai context
powerpilot.exe ai validate plan.json
powerpilot.exe ai apply plan.json
powerpilot.exe ai rollback
powerpilot.exe install
powerpilot.exe uninstall
```

`powerpilot.exe` 是控制台程序；托盘界面由 `powerpilotw.exe` 提供。

后台引擎运行时，脚本里优先用 `ai apply` 修改配置；`set / auto / lock / pause` 更适合引擎未运行或调试场景，直接改文件可能与内存状态竞争。

## 数据位置

- 配置：`%LOCALAPPDATA%\PowerPilot\config.json`
- 方案文件：`%LOCALAPPDATA%\PowerPilot\plans\`
- 日志：`%LOCALAPPDATA%\PowerPilot\logs\`
- 硬件报告：`%LOCALAPPDATA%\PowerPilot\probe.json`
- AI 调教备份：`%LOCALAPPDATA%\PowerPilot\tuning-backups\`

## 卸载

右键 `uninstall.cmd` → 以管理员身份运行。默认保留配置、方案和日志；需要彻底删除时运行：

```powershell
powerpilot.exe uninstall --remove-data
```

## 已知边界

- 电源方案只能控制 CPU 频率、睿频、散热策略等 Windows 层参数；**风扇曲线**属于厂商 EC，需要联想 Legion Toolkit、Fn+Q 或 BIOS 设置。
- 界面使用 wgpu / D3D12 渲染；极老的显卡或远程桌面环境可能需要换回 glow 构建。
- AI 调教是本地协议：数据不会自动上传；AI 生成的方案必须经过校验，应用前自动备份。
- 自动模式默认「安静优先」，不会因为短时高负载就切高性能；需要满载时请手动切「高性能」。
- 待机只会在夜间且电脑空闲一段时间后启用；用户一操作就回到均衡，避免夜里临时操作被低功耗拖慢。

## 开发

```powershell
cargo test
cargo build --release --bin powerpilot --bin powerpilotw
```

技术栈：Rust + eframe/egui + wgpu + tray-icon + powercfg。

`prototype-ps/` 是最早的 PowerShell 原型，仅作行为参考，不参与发布。
