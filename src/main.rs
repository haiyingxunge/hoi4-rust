mod descriptor;
mod gui;
mod launch;

use anyhow::{ensure, Context, Result};
use clap::{Parser, Subcommand};
use descriptor::Descriptor;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(about = "Hearts of Iron IV Mod / DLC 管理器与启动器")]
struct Cli {
    #[arg(short, long, default_value = "launcher_config.yaml")]
    config: PathBuf,
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    /// 应用加载设置并启动游戏（默认）
    Launch,
    /// 应用 YAML 设置
    Apply {
        /// 启用全部 DLC
        #[arg(long)]
        enable_all_dlcs: bool,
    },
    /// 按编号选择 Mod 和 DLC，Mod 编号顺序即首选加载顺序
    Edit,
    /// 查看已安装的 Mod 和 DLC
    List,
}

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    game_exe: PathBuf,
    user_data_dir: Option<PathBuf>,
    launch_args: Vec<String>,
    ignore_error_patterns: Vec<String>,
    enabled_mods: Option<Vec<String>>,
    disabled_dlcs: Option<Vec<String>>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_exe: "./hoi4.exe".into(),
            user_data_dir: None,
            launch_args: vec!["-debug".into(), "-skip_account_link".into()],
            ignore_error_patterns: Vec::new(),
            enabled_mods: None,
            disabled_dlcs: None,
        }
    }
}

#[derive(Default, Deserialize, Serialize, Clone)]
pub struct Load {
    #[serde(default)]
    pub enabled_mods: Vec<String>,
    #[serde(default)]
    pub disabled_dlcs: Vec<String>,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

pub struct Mod {
    pub id: String,
    pub name: String,
    pub display_name: String,
    pub picture: Option<String>,
    pub path: Option<String>,
    pub dependencies: Vec<String>,
}

fn optional_text(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("读取 {}", path.display())),
    }
}

fn id(path: &Path, root: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .to_str()
        .context("描述文件路径不是 Unicode")?
        .replace('\\', "/"))
}

pub fn scan_mods(root: &Path) -> Result<Vec<Mod>> {
    let mods = descriptor::files(&root.join("mod"), "mod", false)?
        .into_iter()
        .map(|path| {
            let text =
                fs::read_to_string(&path).with_context(|| format!("读取 {}", path.display()))?;
            let data =
                Descriptor::parse(&text).with_context(|| format!("解析 {}", path.display()))?;
            Ok(Mod {
                id: id(&path, root)?,
                name: data.name.to_owned(),
                display_name: descriptor::extract_chinese_name(&path, root)?
                    .unwrap_or_else(|| data.name.to_owned()),
                picture: data.picture.map(str::to_owned),
                path: data.path.or(data.archive).map(str::to_owned),
                dependencies: data.dependencies.into_iter().map(str::to_owned).collect(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(order_by_name(mods))
}

/// 按显示名称排序（忽略大小写，同名的按路径稳定排序），仅影响列表顺序，不影响加载顺序。
pub fn order_by_name(mut mods: Vec<Mod>) -> Vec<Mod> {
    mods.sort_by(|a, b| {
        let left = a.display_name.to_lowercase();
        let right = b.display_name.to_lowercase();
        left.cmp(&right)
            .then_with(|| a.display_name.cmp(&b.display_name))
            .then_with(|| a.id.cmp(&b.id))
    });
    mods
}

pub fn locked_dlc(id: &str) -> bool {
    matches!(
        id,
        "dlc/dlc011_german_march_order_music_pack/dlc011.dlc"
            | "dlc/dlc012_allied_radio_music_pack/dlc012.dlc"
            | "dlc/dlc013_sabaton/dlc013.dlc"
            | "dlc/dlc019_sabaton_vol2/dlc019.dlc"
            | "dlc/dlc026_radio_pack/dlc026.dlc"
            | "dlc/dlc030_allied_speeches_pack/dlc030.dlc"
            | "dlc/dlc033_songs_of_the_eastern_front/dlc033.dlc"
    )
}

fn scan_dlcs(root: &Path) -> Result<Vec<(String, String)>> {
    let mut dlcs = Vec::new();
    for dir in ["dlc", "integrated_dlc"] {
        for path in descriptor::files(&root.join(dir), "dlc", true)? {
            let text =
                fs::read_to_string(&path).with_context(|| format!("读取 {}", path.display()))?;
            let data =
                Descriptor::parse(&text).with_context(|| format!("解析 {}", path.display()))?;
            dlcs.push((id(&path, root)?, data.name.to_owned()));
        }
    }
    Ok(dlcs)
}

/// 只把已选模组按依赖关系排序（依赖在前），绝不自动加入未勾选的模组。
pub fn resolve_mods(mods: &[Mod], selected: &[String]) -> Result<Vec<String>> {
    let by_id: HashMap<_, _> = mods.iter().map(|item| (item.id.as_str(), item)).collect();
    let mut by_name: HashMap<&str, Vec<&Mod>> = HashMap::new();
    for item in mods {
        by_name.entry(&item.name).or_default().push(item);
    }
    let chosen: HashSet<&str> = selected
        .iter()
        .filter_map(|path| by_id.get(path.replace('\\', "/").as_str()))
        .map(|item| item.id.as_str())
        .collect();
    fn visit<'a>(
        item: &'a Mod,
        by_name: &HashMap<&str, Vec<&'a Mod>>,
        chosen: &HashSet<&'a str>,
        active: &mut HashSet<&'a str>,
        done: &mut HashSet<&'a str>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if done.contains(item.id.as_str()) {
            return Ok(());
        }
        if !active.insert(&item.id) {
            return Ok(());
        }
        for dependency in &item.dependencies {
            if let Some(matches) = by_name.get(dependency.as_str()) {
                if matches.len() == 1 && chosen.contains(matches[0].id.as_str()) {
                    visit(matches[0], by_name, chosen, active, done, order)?;
                }
            }
        }
        active.remove(item.id.as_str());
        done.insert(&item.id);
        order.push(item.id.clone());
        Ok(())
    }
    let (mut active, mut done, mut order) = (HashSet::new(), HashSet::new(), Vec::new());
    for path in selected {
        let item = by_id
            .get(path.replace('\\', "/").as_str())
            .with_context(|| format!("未安装 Mod {path}"))?;
        visit(item, &by_name, &chosen, &mut active, &mut done, &mut order)?;
    }
    Ok(order)
}

fn select(label: &str, ids: &[&str], current: &[String]) -> Result<Vec<String>> {
    print!("{label}（输入空格分隔的编号，直接回车保留，输入 0 清空）：");
    io::stdout().flush()?;
    let mut line = String::new();
    ensure!(io::stdin().read_line(&mut line)? != 0, "交互输入已关闭");
    match line.trim() {
        "" => Ok(current.to_vec()),
        "0" => Ok(Vec::new()),
        input => input
            .split_whitespace()
            .map(|number| {
                let index = number
                    .parse::<usize>()
                    .with_context(|| format!("无效编号 {number}"))?;
                ensure!((1..=ids.len()).contains(&index), "编号超出范围：{index}");
                Ok(ids[index - 1].to_owned())
            })
            .collect(),
    }
}

fn show(mods: &[Mod], dlcs: &[(String, String)], load: &Load) {
    println!("Mod（括号内为当前加载顺序）");
    for (i, item) in mods.iter().enumerate() {
        let order = load
            .enabled_mods
            .iter()
            .position(|id| id.replace('\\', "/") == item.id)
            .map_or_else(
                || "未启用".to_owned(),
                |position| (position + 1).to_string(),
            );
        println!(
            "  {}. ({order}) {} — {}",
            i + 1,
            item.name,
            item.path.as_deref().unwrap_or(&item.id)
        );
    }
    println!("DLC");
    for (i, (id, name)) in dlcs.iter().enumerate() {
        let state = if locked_dlc(id) {
            "锁定禁用"
        } else if load
            .disabled_dlcs
            .iter()
            .any(|path| path.replace('\\', "/") == *id)
        {
            "禁用"
        } else {
            "启用"
        };
        println!("  {}. [{state}] {name} — {id}", i + 1);
    }
}

pub fn stage_json(path: &Path, data: &Load) -> Result<tempfile::NamedTempFile> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer_pretty(file.as_file_mut(), data)?;
    writeln!(file)?;
    file.as_file().sync_all()?;
    Ok(file)
}

fn main() -> Result<()> {
    if std::env::args_os().len() == 1 {
        return gui::run();
    }
    let cli = Cli::parse();
    let config = match optional_text(&cli.config)? {
        Some(text) => {
            serde_yaml::from_str(&text).with_context(|| format!("解析 {}", cli.config.display()))?
        }
        None if cli.config == Path::new("launcher_config.yaml") => Config::default(),
        None => anyhow::bail!("配置文件不存在：{}", cli.config.display()),
    };
    let base = std::path::absolute(cli.config)?
        .parent()
        .unwrap()
        .to_path_buf();
    let executable = base.join(&config.game_exe);
    let game_dir = executable.parent().unwrap();
    let root = match &config.user_data_dir {
        Some(path) => base.join(path),
        None => PathBuf::from(
            std::env::var_os("USERPROFILE").context("未设置 USERPROFILE，请配置 user_data_dir")?,
        )
        .join("Documents/Paradox Interactive/Hearts of Iron IV"),
    };
    let action = cli.action.unwrap_or(Action::Launch);
    let filters = if matches!(action, Action::Launch) {
        ensure!(
            executable
                .metadata()
                .with_context(|| format!("访问 {}", executable.display()))?
                .is_file(),
            "游戏路径不是文件"
        );
        Some(
            regex::bytes::RegexSet::new(&config.ignore_error_patterns)
                .context("编译 ignore_error_patterns")?,
        )
    } else {
        None
    };
    let dlc_file = root.join("dlc_load.json");
    let mut load: Load = optional_text(&dlc_file)?.map_or_else(
        || Ok(Load::default()),
        |text| {
            serde_json::from_str(text.trim_start_matches('\u{feff}')).context("解析 dlc_load.json")
        },
    )?;
    let mods = scan_mods(&root)?;
    let dlcs = scan_dlcs(game_dir)?;
    let (selected_mods, selected_dlcs) = match action {
        Action::List => {
            show(&mods, &dlcs, &load);
            return Ok(());
        }
        Action::Edit => {
            show(&mods, &dlcs, &load);
            let mod_ids: Vec<_> = mods.iter().map(|item| item.id.as_str()).collect();
            let dlc_ids: Vec<_> = dlcs.iter().map(|(id, _)| id.as_str()).collect();
            let selected_mods = select("启用 Mod", &mod_ids, &load.enabled_mods)?;
            let selected_dlcs = select("禁用 DLC", &dlc_ids, &load.disabled_dlcs)?;
            (
                (selected_mods != load.enabled_mods).then_some(selected_mods),
                (selected_dlcs != load.disabled_dlcs).then_some(selected_dlcs),
            )
        }
        Action::Apply {
            enable_all_dlcs: true,
        } => (config.enabled_mods, Some(Vec::new())),
        Action::Apply {
            enable_all_dlcs: false,
        } => (config.enabled_mods, config.disabled_dlcs),
        Action::Launch => (
            Some(
                config
                    .enabled_mods
                    .unwrap_or_else(|| load.enabled_mods.clone()),
            ),
            config.disabled_dlcs,
        ),
    };
    if let Some(selected) = selected_mods {
        load.enabled_mods = resolve_mods(&mods, &selected)?;
    }
    if let Some(selected) = selected_dlcs {
        let installed: HashSet<_> = dlcs.iter().map(|(id, _)| id.as_str()).collect();
        let mut seen = HashSet::new();
        load.disabled_dlcs.clear();
        for path in selected {
            let path = path.replace('\\', "/");
            ensure!(installed.contains(path.as_str()), "未安装 DLC {path}");
            if seen.insert(path.clone()) {
                load.disabled_dlcs.push(path);
            }
        }
    }
    write_load(&root, &load, &dlcs)?;
    if let Some(filters) = filters {
        launch::run(&executable, &config.launch_args, &root, &filters)?;
    }
    Ok(())
}

fn write_load(root: &Path, load: &Load, dlcs: &[(String, String)]) -> Result<()> {
    let mut load = load.clone();
    for (id, _) in dlcs {
        if locked_dlc(id)
            && !load
                .disabled_dlcs
                .iter()
                .any(|path| path.replace('\\', "/") == *id)
        {
            load.disabled_dlcs.push(id.clone());
        }
    }
    let dlc_file = root.join("dlc_load.json");
    let content_file = root.join("content_load.json");
    let mut content: Load = optional_text(&content_file)?.map_or_else(
        || Ok(Load::default()),
        |text| {
            serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .context("解析 content_load.json")
        },
    )?;
    content.enabled_mods.clone_from(&load.enabled_mods);
    content.disabled_dlcs.clone_from(&load.disabled_dlcs);
    fs::create_dir_all(&root).with_context(|| format!("创建 {}", root.display()))?;
    let dlc_stage = stage_json(&dlc_file, &load).context("准备 dlc_load.json")?;
    let content_stage = stage_json(&content_file, &content).context("准备 content_load.json")?;
    dlc_stage.persist(dlc_file).context("写入 dlc_load.json")?;
    content_stage
        .persist(content_file)
        .context("写入 content_load.json")?;
    Ok(())
}
