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
- 在顶部切换、保存或另存预设。预设保存在当前工作目录的 `presets/` 中，文件名支持中文。切换预设会载入其中的模组、DLC 和启动参数。
- 在底部切换 `-debug` 和 `-skip_account_link`。点击「仅应用配置」会保存当前预设并写入游戏加载设置。点击「应用并启动游戏」还会启动游戏。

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
