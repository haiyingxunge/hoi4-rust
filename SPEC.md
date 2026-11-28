# 轻量级游戏 Mod 管理器与启动器 (Rust CLI / TUI)

## 目标
编写一个单文件 Rust 可执行程序，替代卡顿的第三方启动器，实现秒开游戏与 Mod 排序加载。

## 核心功能规格
1. **配置文件 (`launcher_config.yaml`)**：
   - `game_exe`: 游戏主程序路径（默认 `./hoi4.exe`）
   - `user_data_dir`: 文档数据目录（自动识别 `%USERPROFILE%\Documents\Paradox Interactive\Hearts of Iron IV`）
   - `launch_args`: 字符串数组，默认 `["-debug", "-skip_account_link"]`
   - `ignore_error_patterns`: 正则数组，用于过滤原版引擎无害噪音日志
2. **Mod 扫描与依赖解析**：
   - 读取 `user_data_dir/mod/*.mod` 文本文件，提取 `name`、`path`、`dependencies`。
   - 对比 `dlc_load.json` 中的 `enabled_mods`，在终端提供简单的勾选/排序交互或直接按配置写入 `dlc_load.json` 和 `content_load.json`。
3. **进程启动与日志实时清洗**：
   - 若同级目录无 `steam_appid.txt`，自动写入 `394360`（避免主程序反向拉起官方启动器）。
   - 使用 `std::process::Command` 带参数拉起 `game_exe`。
   - 异步监听 `logs/error.log`，按 `ignore_error_patterns` 过滤后写入 `logs/clean_error.log`。

## DLC 扫描与管理模块
1. **自动扫描已安装 DLC**：
   - 遍历 `game_dir/dlc/*/*.dlc` 与 `game_dir/integrated_dlc/*/*.dlc`。
   - 解析 `.dlc` 文本文件中的 `name = "..."` 字段作为显示名称，记录其相对于游戏根目录的路径（统一使用正斜杠 `/`）。
2. **读写开关状态**：
   - 读取 `user_data_dir/dlc_load.json` 中的 `disabled_dlcs` 数组。
   - 终端或配置文件（`launcher_config.yaml` 中新增 `disabled_dlcs` 列表）支持一键全开（清空 `disabled_dlcs`）或按编号勾选禁用特定 DLC，写入前保留原有的 `enabled_mods` 字段不被覆盖。