# HOI4 极速启动器

适用于 Windows 的《钢铁雄心 IV》启动器，使用 Rust 和 eframe/egui 构建。可在桌面界面或命令行管理模组加载顺序、DLC 开关和启动参数。

## 构建与首次启动

需要已安装的《钢铁雄心 IV》、Rust 稳定版工具链，以及 Windows 的 MSVC C++ 构建工具和 Windows SDK。图形界面使用系统字体 `C:\Windows\Fonts\msyh.ttc`。

在仓库根目录打开 PowerShell，执行以下命令。如果已经有 `launcher_config.yaml`，跳过复制步骤。

```powershell
cargo build --release --locked
Copy-Item .\launcher_config.example.yaml .\launcher_config.yaml
```

编辑 `launcher_config.yaml`，将 `game_exe` 指向实际的 `hoi4.exe`。`user_data_dir` 留空时，启动器使用 `%USERPROFILE%\Documents\Paradox Interactive\Hearts of Iron IV`。如果文档目录已迁移，请填写实际路径。Windows 路径可以使用正斜杠。完整字段见[配置示例](launcher_config.example.yaml)。

从包含配置文件的目录运行以下命令，无参数时打开图形界面。

```powershell
.\target\release\hoi4-launcher.exe
```

## 图形界面

- 在左侧搜索、勾选和排序模组，右侧管理 DLC 开关。启动器从用户数据目录的 `mod/*.mod` 读取模组描述符，可通过描述符找到 Steam 创意工坊中的模组内容。
- 模组列表默认按显示名称排序（忽略大小写），与加载顺序无关；中文名从描述符或文本文件中提取，取不到时退回 `name` 字段。
- 模组行会显示描述符 `picture` 指向的缩略图；找不到图片时只显示名称。图片按需加载一次并缓存，路径为绝对路径或相对用户数据目录。
- 勾选顺序即加载顺序。应用配置时只把已勾选的模组按依赖关系排序（依赖在前），**不会**自动勾选或加入未选中的模组。依赖未安装或未勾选时直接跳过，不报错。
- 在顶部切换、保存或另存预设。预设保存在当前工作目录的 `presets/` 中，文件名支持中文。切换预设会载入其中的模组、DLC 和启动参数。
- 在底部切换 `-debug` 和 `-skip_account_link`。点击「仅应用配置」会保存当前预设并写入游戏加载设置。点击「应用并启动游戏」还会启动游戏，按钮随后变成「停止游戏」。
- 游戏运行期间无法再次应用配置；状态栏会显示运行时长，游戏退出后显示退出状态。

## 命令行

```powershell
.\target\release\hoi4-launcher.exe list
.\target\release\hoi4-launcher.exe edit
.\target\release\hoi4-launcher.exe apply
.\target\release\hoi4-launcher.exe apply --enable-all-dlcs
.\target\release\hoi4-launcher.exe launch
.\target\release\hoi4-launcher.exe --config .\launcher_config.yaml list
```

| 命令 | 用途 |
| --- | --- |
| `list` | 查看已安装的模组和 DLC、启用状态及加载顺序 |
| `edit` | 按编号交互选择。用空格分隔编号，回车保留，输入 `0` 清空当前选择 |
| `apply` | 应用 YAML 中的模组和 DLC 设置 |
| `apply --enable-all-dlcs` | 应用 YAML 中的模组设置并启用全部 DLC |
| `launch` | 应用加载设置并启动游戏 |

在 CLI 配置中，`enabled_mods` 和 `disabled_dlcs` 为 `null` 时沿用游戏加载文件中的选择，为 `[]` 时清空对应列表。`disabled_dlcs: []` 表示启用全部 DLC。模组和 DLC 的路径标识可从 `list` 的 DLC 输出、模组描述符位置或现有加载文件中取得。应用模组选择时，所需依赖会排在对应模组之前。

## 游戏文件与日志

应用配置会更新用户数据目录下的 `dlc_load.json` 和 `content_load.json`。启动时，如游戏目录缺少 `steam_appid.txt`，启动器会创建该文件并写入 Steam App ID `394360`。`ignore_error_patterns` 用于过滤 `logs/error.log`，结果写入同目录下的 `clean_error.log`。

## DLC 显示已启用但游戏内未加载

启动器只写出 `disabled_dlcs`，游戏能否真正加载某个 DLC 还取决于 Steam 授权。用 Steam 模拟器（CreamAPI）时，常见原因是 `cream_api.ini` 里出现了重复的 `[steam]` 段：

```ini
; Hearts of Iron IV
[steam]
appid = 394360
...
; Imperator: Rome
[steam]
appid = 859580   ; 后出现的段会覆盖前面，实际生效的是这一个
```

解析器读到最后一段，appid 变成另一个游戏，于是所有 HOI4 DLC 都被判为未拥有，`logs/error.log` 里会有大量 `Could not find DLC '…' in store backend`，`system.log` 中 `Active DLC Count: 0`。

处理方法（任一即可，建议两件都做）：

1. 每个游戏的 `cream_api.ini` 只保留自己的一段 `[steam]`，把其他游戏的段落移走。
2. 启动器启动游戏时已自动设置 `SteamAppId` / `SteamGameId` 环境变量（取 `steam_appid.txt` 的值，缺省 `394360`），Cream 会优先使用它。

验证方式：启动游戏后检查 `system.log` 的 `Active DLC Count`，正常应大于 0。
