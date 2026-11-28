use crate::{resolve_mods, scan_dlcs, scan_mods, write_load, Config, Load, Mod};
use anyhow::{ensure, Context, Result};
use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, Layout, RichText, Stroke,
    TextureHandle, Vec2, Widget,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::Child,
    time::Instant,
};

const BG: Color32 = Color32::from_rgb(24, 26, 31);
const CARD: Color32 = Color32::from_rgb(34, 37, 44);
const BLUE: Color32 = Color32::from_rgb(59, 130, 246);
const GREEN: Color32 = Color32::from_rgb(16, 185, 129);
const RED: Color32 = Color32::from_rgb(239, 68, 68);
const MUTED: Color32 = Color32::from_rgb(148, 158, 173);

struct GameSession {
    child: Child,
    clean_out: BufWriter<File>,
    offset: u64,
    filters: regex::bytes::RegexSet,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preset {
    game_exe: PathBuf,
    user_data_dir: Option<PathBuf>,
    launch_args: Vec<String>,
    ignore_error_patterns: Vec<String>,
    enabled_mods: Vec<String>,
    disabled_dlcs: Vec<String>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}
impl Default for Preset {
    fn default() -> Self {
        Self {
            game_exe: "./hoi4.exe".into(),
            user_data_dir: None,
            launch_args: vec!["-debug".into(), "-skip_account_link".into()],
            ignore_error_patterns: vec![],
            enabled_mods: vec![],
            disabled_dlcs: vec![],
            other: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct Icon(&'static str);
impl egui::Widget for Icon {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
        let p = ui.painter();
        let c = rect.center();
        let col = if response.hovered() { BLUE } else { MUTED };
        let stroke = Stroke::new(1.7_f32, col);
        match self.0 {
            "save" => {
                let r = rect.shrink(3.0);
                p.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
                p.line_segment(
                    [
                        r.left_top() + Vec2::new(2., 0.),
                        r.right_top() + Vec2::new(-2., 0.),
                    ],
                    stroke,
                );
                p.rect_stroke(
                    egui::Rect::from_center_size(c + Vec2::new(0., 3.), Vec2::new(8., 5.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
            "plus" => {
                p.rect_stroke(rect.shrink(3.), 3., stroke, egui::StrokeKind::Middle);
                p.line_segment([c - Vec2::new(4., 0.), c + Vec2::new(4., 0.)], stroke);
                p.line_segment([c - Vec2::new(0., 4.), c + Vec2::new(0., 4.)], stroke);
            }
            "edit" => {
                p.line_segment(
                    [c + Vec2::new(-5., 5.), c + Vec2::new(4., -4.)],
                    Stroke::new(3_f32, col),
                );
                p.line_segment([c + Vec2::new(-6., 6.), c + Vec2::new(-2., 5.)], stroke);
            }
            "trash" => {
                p.line_segment([c + Vec2::new(-5., -4.), c + Vec2::new(5., -4.)], stroke);
                p.line_segment([c + Vec2::new(-3., -6.), c + Vec2::new(3., -6.)], stroke);
                p.rect_stroke(
                    egui::Rect::from_min_max(c + Vec2::new(-4., -2.), c + Vec2::new(4., 6.)),
                    1.,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
            "refresh" => {
                p.circle_stroke(c, 6., stroke);
                p.line_segment([c + Vec2::new(3., -6.), c + Vec2::new(7., -5.)], stroke);
                p.line_segment([c + Vec2::new(7., -5.), c + Vec2::new(6., -1.)], stroke);
            }
            "search" => {
                p.circle_stroke(c - Vec2::new(2., 2.), 5., stroke);
                p.line_segment([c + Vec2::new(2., 2.), c + Vec2::new(7., 7.)], stroke);
            }
            "up" => {
                p.line_segment([c + Vec2::new(0., 6.), c - Vec2::new(0., 5.)], stroke);
                p.line_segment([c - Vec2::new(0., 5.), c + Vec2::new(-5., 0.)], stroke);
                p.line_segment([c - Vec2::new(0., 5.), c + Vec2::new(5., 0.)], stroke);
            }
            "down" => {
                p.line_segment([c - Vec2::new(0., 6.), c + Vec2::new(0., 5.)], stroke);
                p.line_segment([c + Vec2::new(0., 5.), c + Vec2::new(-5., 0.)], stroke);
                p.line_segment([c + Vec2::new(0., 5.), c + Vec2::new(5., 0.)], stroke);
            }
            "play" => {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + Vec2::new(-4., -7.),
                        c + Vec2::new(6., 0.),
                        c + Vec2::new(-4., 7.),
                    ],
                    col,
                    Stroke::NONE,
                ));
            }
            "check" => {
                p.circle_stroke(c, 7., Stroke::new(2_f32, GREEN));
                p.line_segment([c + Vec2::new(-4., 0.), c + Vec2::new(-1., 3.)], stroke);
                p.line_segment([c + Vec2::new(-1., 3.), c + Vec2::new(5., -4.)], stroke);
            }
            _ => {
                p.circle_stroke(c, 6., stroke);
            }
        }
        response
    }
}

fn load_config() -> Result<(PathBuf, Config)> {
    let cwd = std::env::current_dir()?;
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().context("无法确定启动器目录")?;
    let project = exe_dir
        .parent()
        .and_then(Path::parent)
        .filter(|dir| dir.join("Cargo.toml").is_file());
    for dir in [Some(cwd.as_path()), Some(exe_dir), project]
        .into_iter()
        .flatten()
    {
        let path = dir.join("launcher_config.yaml");
        if let Some(text) = crate::optional_text(&path)? {
            let config =
                serde_yaml::from_str(&text).with_context(|| format!("解析 {}", path.display()))?;
            return Ok((dir.to_path_buf(), config));
        }
    }
    anyhow::bail!("找不到 launcher_config.yaml，请在启动器旁或项目目录中配置游戏路径")
}
fn roots(base: &Path, config: &Config) -> (PathBuf, PathBuf) {
    let game_path = Path::new(&config.game_exe);
    let game = if game_path.is_absolute() {
        game_path.to_path_buf()
    } else {
        base.join(game_path)
    };
    let user = config
        .user_data_dir
        .as_ref()
        .map(|p| {
            if p.is_absolute() {
                p.clone()
            } else {
                base.join(p)
            }
        })
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap())
                .join("Documents/Paradox Interactive/Hearts of Iron IV")
        });
    (game, user)
}
fn parse_load(path: &Path) -> Result<Load> {
    if !path.exists() {
        return Ok(Load::default());
    }
    let text = fs::read_to_string(path).with_context(|| format!("读取 {}", path.display()))?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .with_context(|| format!("解析 {}", path.display()))?)
}

struct App {
    base: PathBuf,
    config: Config,
    preset: Preset,
    files: Vec<PathBuf>,
    selected: usize,
    mods: Vec<Mod>,
    dlcs: Vec<(String, String)>,
    load: Load,
    mod_textures: BTreeMap<String, TextureHandle>,
    search: String,
    only_enabled: bool,
    new_name: String,
    rename_name: String,
    modal: Option<Modal>,
    debug: bool,
    skip_link: bool,
    game: Option<GameSession>,
    status: String,
    elapsed: String,
    started: Instant,
}
enum Modal {
    SaveAs,
    Rename,
    ConfirmDelete,
}

impl App {
    fn new() -> Result<Self> {
        let (base, config) = load_config()?;
        let (game, user) = roots(&base, &config);
        ensure!(
            game.is_file(),
            "找不到游戏程序 {}，请检查 launcher_config.yaml",
            game.display()
        );
        let mods = scan_mods(&user)?;
        let dlcs = scan_dlcs(&game.parent().unwrap().to_path_buf())?;
        let load = parse_load(&user.join("dlc_load.json"))?;
        let mut app = Self {
            preset: Preset::default(),
            base: base.clone(),
            config,
            files: vec![],
            selected: 0,
            mods,
            dlcs,
            load,
            mod_textures: BTreeMap::new(),
            search: String::new(),
            only_enabled: false,
            new_name: String::new(),
            rename_name: String::new(),
            modal: None,
            debug: true,
            skip_link: true,
            game: None,
            status: "就绪".into(),
            elapsed: "—".into(),
            started: Instant::now(),
        };
        app.refresh_presets(&base.join("presets"))?;
        if let Some(index) = app
            .files
            .iter()
            .position(|p| p.file_name() == Some(std::ffi::OsStr::new("launcher_config.yaml")))
        {
            app.selected = index;
        }
        app.preset = app.read_selected()?;
        app.apply_preset();
        Ok(app)
    }
    fn refresh_presets(&mut self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir).with_context(|| format!("创建 {}", dir.display()))?;
        self.files = fs::read_dir(dir)?
            .map(|entry| {
                let path = entry?.path();
                Ok(path)
            })
            .collect::<Result<Vec<_>>>()?;
        self.files.retain(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("yaml"))
        });
        self.files.sort();
        if self.files.is_empty() {
            let default = dir.join("默认配置.yaml");
            fs::write(&default, serde_yaml::to_string(&Preset::default())?)?;
            self.files.push(default);
        }
        self.selected = self.selected.min(self.files.len() - 1);
        Ok(())
    }
    fn read_selected(&self) -> Result<Preset> {
        let path = &self.files[self.selected];
        let text = fs::read_to_string(path).with_context(|| format!("读取 {}", path.display()))?;
        Ok(serde_yaml::from_str(&text).with_context(|| format!("解析 {}", path.display()))?)
    }
    fn apply_preset(&mut self) {
        self.load.enabled_mods = self.preset.enabled_mods.clone();
        self.load.disabled_dlcs = self.preset.disabled_dlcs.clone();
        self.debug = self.preset.launch_args.iter().any(|a| a == "-debug");
        self.skip_link = self
            .preset
            .launch_args
            .iter()
            .any(|a| a == "-skip_account_link");
    }
    fn collect_preset(&mut self) {
        self.preset.enabled_mods = self.load.enabled_mods.clone();
        self.preset.disabled_dlcs = self.load.disabled_dlcs.clone();
        self.preset
            .launch_args
            .retain(|a| a != "-debug" && a != "-skip_account_link");
        if self.debug {
            self.preset.launch_args.push("-debug".into());
        }
        if self.skip_link {
            self.preset.launch_args.push("-skip_account_link".into());
        }
    }
    fn save(&mut self) -> Result<()> {
        self.collect_preset();
        let path = &self.files[self.selected];
        fs::write(path, serde_yaml::to_string(&self.preset)?)
            .with_context(|| format!("写入 {}", path.display()))?;
        self.status = format!("已保存：{}", path.file_name().unwrap().to_string_lossy());
        Ok(())
    }
    fn select_preset(&mut self, index: usize) -> Result<()> {
        self.selected = index;
        self.preset = self.read_selected()?;
        self.apply_preset();
        self.status = "已加载配置预设".into();
        Ok(())
    }
    fn rescan(&mut self) -> Result<()> {
        let (game, user) = roots(&self.base, &self.config);
        self.mods = scan_mods(&user)?;
        self.dlcs = scan_dlcs(game.parent().unwrap())?;
        self.load = parse_load(&user.join("dlc_load.json"))?;
        self.status = format!(
            "扫描完成：{} 个模组，{} 个 DLC",
            self.mods.len(),
            self.dlcs.len()
        );
        Ok(())
    }
    fn apply_load(&mut self) -> Result<()> {
        let (_game, user) = roots(&self.base, &self.config);
        let chosen: Vec<String> = self.load.enabled_mods.clone();
        self.load.enabled_mods = resolve_mods(&self.mods, &chosen)?;
        let installed: HashSet<_> = self.dlcs
            .iter()
            .map(|(id, _)| id.as_str())
            .collect();
        for id in &self.load.disabled_dlcs {
            ensure!(installed.contains(id.as_str()), "未安装 DLC {id}");
        }
        write_load(&user, &self.load, &self.dlcs)?;
        self.save()?;
        Ok(())
    }
    fn launch_game(&mut self) -> Result<()> {
        let (game, user) = roots(&self.base, &self.config);
        ensure!(
            game.metadata()?.is_file(),
            "游戏路径不是文件：{}",
            game.display()
        );
        let mut args = self.preset.launch_args.clone();
        if self.debug && !args.iter().any(|a| a == "-debug") {
            args.push("-debug".into());
        }
        if !self.skip_link {
            args.retain(|a| a != "-skip_account_link");
        } else if !args.iter().any(|a| a == "-skip_account_link") {
            args.push("-skip_account_link".into());
        }
        let filters = regex::bytes::RegexSet::new(&self.preset.ignore_error_patterns)?;
        let (child, clean_out) = crate::launch::start(&game, &args, &user)?;
        self.game = Some(GameSession {
            child,
            clean_out,
            offset: 0,
            filters,
        });
        self.status = "游戏启动中…".into();
        self.elapsed = "—".into();
        self.started = Instant::now();
        Ok(())
    }
    fn stop_game(&mut self) {
        if let Some(mut g) = self.game.take() {
            let _ = g.child.kill();
        }
    }
    fn poll_game(&mut self) {
        if let Some(g) = self.game.as_mut() {
            match g.child.try_wait() {
                Ok(Some(status)) => {
                    let user = roots(&self.base, &self.config).1;
                    crate::launch::drain(
                        &user.join("logs/error.log"),
                        &mut g.clean_out,
                        &g.filters,
                        &mut g.offset,
                        true,
                    )
                    .ok();
                    g.clean_out.flush().ok();
                    if status.success() {
                        self.status = "游戏已退出".into();
                    } else {
                        self.status = format!("游戏异常退出：{status:#}").into();
                    }
                    self.game = None;
                }
                Ok(None) => {
                    crate::launch::drain(
                        &roots(&self.base, &self.config).1.join("logs/error.log"),
                        &mut g.clean_out,
                        &g.filters,
                        &mut g.offset,
                        false,
                    )
                    .ok();
                    g.clean_out.flush().ok();
                    self.status = "游戏运行中".into();
                    self.elapsed = format!(
                        "{:.2}s",
                        self.started.elapsed().as_secs_f64()
                    );
                }
                Err(err) => {
                    self.status = format!("跟踪游戏失败：{err:#}");
                    self.game = None;
                }
            }
        } else {
            self.elapsed = format!(
                "{:.2}s",
                self.started.elapsed().as_secs_f64()
            );
        }
    }
    fn persist(&mut self, launch: bool) -> Result<()> {
        if launch {
            if let Some(_) = self.game {
                ensure!(false, "游戏已运行中，先停止它");
            }
            self.apply_load()?;
            self.launch_game()?;
        } else {
            self.apply_load()?;
            self.status = "配置已应用".into();
            self.elapsed = format!(
                "{:.2}s",
                self.started.elapsed().as_secs_f64()
            );
        }
        Ok(())
    }
    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::new()
            .fill(CARD)
            .corner_radius(8.)
            .inner_margin(12.)
            .show(ui, add)
            .inner
    }
    fn mod_list(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("模组列表");
                ui.label(
                    RichText::new(format!(
                        "{} / {}",
                        self.load.enabled_mods.len(),
                        self.mods.len()
                    ))
                    .color(MUTED),
                );
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                Icon("search").ui(ui);
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("按名称或文件夹搜索…")
                        .desired_width(f32::INFINITY),
                );
            });
            ui.horizontal(|ui| {
                if ui.small_button("全选").clicked() {
                    self.load.enabled_mods = self.mods.iter().map(|m| m.id.clone()).collect();
                }
                if ui.small_button("全不选").clicked() {
                    self.load.enabled_mods.clear();
                }
                ui.checkbox(&mut self.only_enabled, "仅看已启用");
            });
            egui::ScrollArea::vertical().id_salt("mods").show(ui, |ui| {
                let matches: Vec<usize> = self
                    .mods
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| {
                        (!self.only_enabled || self.load.enabled_mods.contains(&m.id))
                            && (self.search.is_empty()
                                || m.display_name
                                    .to_lowercase()
                                    .contains(&self.search.to_lowercase())
                                || m.id.to_lowercase().contains(&self.search.to_lowercase()))
                    })
                    .map(|(i, _)| i)
                    .collect();
                for i in matches {
                    self.mod_row(ui, i);
                }
            });
        });
    }
    fn mod_thumbnail(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        path: Option<&str>,
        picture: Option<&str>,
    ) -> Option<TextureHandle> {
        if let Some(tex) = self.mod_textures.get(id) {
            return Some(tex.clone());
        }
        let user = roots(&self.base, &self.config).1;
        let mut dirs = Vec::new();
        if let Some(p) = path {
            let p = Path::new(p).to_path_buf();
            if p.is_absolute() {
                dirs.push(p);
            } else {
                dirs.push(user.join(p));
            }
        }
        dirs.push(user.join(id));
        for dir in dirs {
            let file = dir.join(picture.unwrap_or("thumbnail.png"));
            let bytes = fs::read(&file).ok()?;
            let mut img = image::load_from_memory(&bytes).ok()?;
            img = img.thumbnail(48, 48);
            let buf = img.to_rgba8();
            let color = egui::epaint::ColorImage::from_rgba_unmultiplied(
                [buf.width() as usize, buf.height() as usize],
                buf.as_flat_samples().as_slice(),
            );
            let handle = ui.ctx().load_texture(id, color, Default::default());
            self.mod_textures.insert(id.to_string(), handle.clone());
            return Some(handle);
        }
        None
    }
    fn mod_row(&mut self, ui: &mut egui::Ui, index: usize) {
        let id = self.mods[index].id.clone();
        let name = self.mods[index].display_name.clone();
        let picture = self.mods[index].picture.clone();
        let path = self.mods[index].path.clone();
        let enabled = self.load.enabled_mods.contains(&id);
        let texture = self.mod_thumbnail(ui, &id, path.as_deref(), picture.as_deref());
        egui::Frame::new()
            .fill(Color32::from_rgb(29, 32, 39))
            .corner_radius(5.)
            .inner_margin(7.)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let mut state = enabled;
                    if ui.checkbox(&mut state, "").changed() {
                        if state {
                            if !self.load.enabled_mods.contains(&id) {
                                self.load.enabled_mods.push(id.clone());
                            }
                        } else {
                            self.load.enabled_mods.retain(|x| x != &id);
                        }
                    }
                    let order = self
                        .load
                        .enabled_mods
                        .iter()
                        .position(|x| x == &id)
                        .map_or("—".into(), |i| (i + 1).to_string());
                    ui.label(RichText::new(order).color(BLUE).strong());
                    ui.horizontal(|ui| {
                        if let Some(tex) = texture {
                            ui.image((tex.id(), tex.size_vec2()));
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(name).strong().color(if enabled {
                                Color32::WHITE
                            } else {
                                MUTED
                            }));
                        });
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(pos) = self.load.enabled_mods.iter().position(|x| x == &id) {
                            if ui
                                .add_enabled(pos + 1 < self.load.enabled_mods.len(), Icon("down"))
                                .clicked()
                            {
                                self.load.enabled_mods.swap(pos, pos + 1);
                            }
                            if ui.add_enabled(pos > 0, Icon("up")).clicked() {
                                self.load.enabled_mods.swap(pos, pos - 1);
                            }
                        }
                    });
                });
            });
        ui.add_space(4.);
    }
    fn dlc_list(&mut self, ui: &mut egui::Ui) {
        Self::card(ui, |ui| {
            ui.heading("DLC 扩展包管理");
            ui.add_space(8.);
            ui.horizontal(|ui| {
                if ui.small_button("全部启用").clicked() {
                    self.load.disabled_dlcs.clear();
                }
                if ui.small_button("全部禁用").clicked() {
                    self.load.disabled_dlcs = self.dlcs.iter().map(|(id, _)| id.clone()).collect();
                }
            });
            egui::ScrollArea::vertical().id_salt("dlcs").show(ui, |ui| {
                for (id, name) in &self.dlcs {
                    let locked = crate::locked_dlc(id);
                    let mut enabled = !locked && !self.load.disabled_dlcs.contains(id);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!locked, egui::Checkbox::new(&mut enabled, ""))
                            .changed()
                        {
                            if enabled {
                                self.load.disabled_dlcs.retain(|x| x != id);
                            } else if !self.load.disabled_dlcs.contains(id) {
                                self.load.disabled_dlcs.push(id.clone());
                            }
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new(name).strong());
                            if locked {
                                ui.label(RichText::new("锁定禁用").small().color(MUTED));
                            }
                            ui.label(RichText::new(id).small().color(MUTED));
                        });
                    });
                    ui.separator();
                }
            });
        });
    }
    fn preset_bar(&mut self, ui: &mut egui::Ui) -> Result<()> {
        let preset_dir = self.base.join("presets");
        let mut result = Ok(());
        egui::Frame::new()
            .fill(CARD)
            .inner_margin(10.)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("预设").strong());
                    let selected = self.files[self.selected]
                        .file_stem()
                        .unwrap()
                        .to_string_lossy()
                        .to_string();
                    egui::ComboBox::from_id_salt("preset_combo")
                        .selected_text(selected)
                        .width(200.)
                        .show_ui(ui, |ui| {
                            for i in 0..self.files.len() {
                                let label = self.files[i]
                                    .file_stem()
                                    .unwrap()
                                    .to_string_lossy()
                                    .to_string();
                                if ui.selectable_label(i == self.selected, label).clicked() {
                                    result = self.select_preset(i);
                                }
                            }
                        });
                    ui.separator();
                    if ui.add(Icon("save")).on_hover_text("保存").clicked() {
                        result = self.save();
                    }
                    if ui.add(Icon("plus")).on_hover_text("另存为").clicked() {
                        self.new_name.clear();
                        self.modal = Some(Modal::SaveAs);
                    }
                    if ui.add(Icon("edit")).on_hover_text("重命名").clicked() {
                        self.rename_name = self.files[self.selected]
                            .file_stem()
                            .unwrap()
                            .to_string_lossy()
                            .to_string();
                        self.modal = Some(Modal::Rename);
                    }
                    if ui.add(Icon("trash")).on_hover_text("删除").clicked() {
                        self.modal = Some(Modal::ConfirmDelete);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(Icon("refresh")).on_hover_text("刷新模组").clicked() {
                            result = self.rescan();
                        }
                    });
                });
            });
        if result.is_err() {
            return result;
        }
        if let Some(modal) = self.modal.take() {
            match modal {
                Modal::SaveAs => {
                    let mut open = true;
                    egui::Window::new("另存为预设")
                        .open(&mut open)
                        .collapsible(false)
                        .show(ui.ctx(), |ui| {
                            ui.label("预设名称（支持中文）");
                            ui.text_edit_singleline(&mut self.new_name);
                            ui.horizontal(|ui| {
                                if ui.button("保存").clicked() {
                                    result = (|| {
                                        ensure!(!self.new_name.trim().is_empty(), "预设名不能为空");
                                        let name = self.new_name.trim().to_owned();
                                        ensure!(
                                            Path::new(&name)
                                                .file_name()
                                                .is_some_and(|n| n == name.as_str()),
                                            "预设名不能包含路径"
                                        );
                                        let path = preset_dir.join(format!("{name}.yaml"));
                                        ensure!(!path.exists(), "预设已存在");
                                        self.files.push(path);
                                        self.selected = self.files.len() - 1;
                                        self.save()?;
                                        self.modal = None;
                                        Ok(())
                                    })();
                                }
                                if ui.button("取消").clicked() {
                                    self.modal = None;
                                }
                            });
                        });
                    if open && self.modal.is_none() {
                        self.modal = Some(Modal::SaveAs);
                    }
                }
                Modal::Rename => {
                    let mut open = true;
                    egui::Window::new("重命名预设")
                        .open(&mut open)
                        .collapsible(false)
                        .show(ui.ctx(), |ui| {
                            ui.text_edit_singleline(&mut self.rename_name);
                            ui.horizontal(|ui| {
                                if ui.button("重命名").clicked() {
                                    result = (|| {
                                        ensure!(
                                            !self.rename_name.trim().is_empty(),
                                            "预设名不能为空"
                                        );
                                        let new = preset_dir
                                            .join(format!("{}.yaml", self.rename_name.trim()));
                                        ensure!(!new.exists(), "预设已存在");
                                        fs::rename(&self.files[self.selected], &new)?;
                                        self.files[self.selected] = new;
                                        self.status = "预设已重命名".into();
                                        self.modal = None;
                                        Ok(())
                                    })();
                                }
                                if ui.button("取消").clicked() {
                                    self.modal = None;
                                }
                            });
                        });
                    if open && self.modal.is_none() {
                        self.modal = Some(Modal::Rename);
                    }
                }
                Modal::ConfirmDelete => {
                    let mut open = true;
                    egui::Window::new("删除预设")
                        .open(&mut open)
                        .collapsible(false)
                        .show(ui.ctx(), |ui| {
                            ui.label("确定删除当前预设？");
                            ui.horizontal(|ui| {
                                if ui.button("删除").clicked() {
                                    result = (|| {
                                        fs::remove_file(&self.files[self.selected])?;
                                        self.refresh_presets(&preset_dir)?;
                                        self.selected = 0;
                                        self.preset = self.read_selected()?;
                                        self.apply_preset();
                                        self.modal = None;
                                        Ok(())
                                    })();
                                }
                                if ui.button("取消").clicked() {
                                    self.modal = None;
                                }
                            });
                        });
                    if open && self.modal.is_none() {
                        self.modal = Some(Modal::ConfirmDelete);
                    }
                }
            }
        }
        result
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_game();
        egui::TopBottomPanel::top("top")
            .exact_height(58.)
            .show(ctx, |ui| {
                if let Err(e) = self.preset_bar(ui) {
                    self.status = format!("错误：{e:#}");
                }
            });
        egui::TopBottomPanel::bottom("bottom")
            .exact_height(72.)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(CARD)
                    .inner_margin(10.)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(format!(
                                    "已启用 {} / {} 个模组 | {} 个 DLC",
                                    self.load.enabled_mods.len(),
                                    self.dlcs
                                        .iter()
                                        .filter(|(id, _)| !crate::locked_dlc(id)
                                            && !self.load.disabled_dlcs.contains(id))
                                        .count(),
                                    self.dlcs.len()
                                ));
                                ui.label(
                                    RichText::new(format!("{} · {}", self.status, self.elapsed))
                                        .small()
                                        .color(MUTED),
                                );
                            });
                            ui.separator();
                            ui.checkbox(&mut self.debug, "-debug 调试模式");
                            ui.checkbox(&mut self.skip_link, "-skip_account_link 跳过账号");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.game.is_none() {
                                    let start = ui.add_enabled(
                                        true,
                                        egui::Button::new(
                                            RichText::new("应用并启动游戏")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(GREEN)
                                        .min_size(Vec2::new(190.0, 42.0)),
                                    );
                                    if start.clicked() {
                                        if let Err(e) = self.persist(true) {
                                            self.status = format!("错误：{e:#}");
                                        }
                                    }
                                } else {
                                    let stop = ui.add_enabled(
                                        true,
                                        egui::Button::new(
                                            RichText::new("停止游戏")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(RED)
                                        .min_size(Vec2::new(190.0, 42.0)),
                                    );
                                    if stop.clicked() {
                                        self.stop_game();
                                        self.game = None;
                                        self.status = "游戏已停止".into();
                                    }
                                }
                                ui.add_enabled(
                                    self.game.is_none(),
                                    egui::Button::new("仅应用配置")
                                        .fill(BLUE)
                                        .min_size(Vec2::new(140.0, 42.0)),
                                );
                                ui.add_space(8.);
                                Icon("play").ui(ui);
                                Icon("check").ui(ui);
                            });
                        });
                    });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(12.))
            .show(ctx, |ui| {
                let left_width = ui.available_width() * 0.65;
                ui.columns(2, |columns| {
                    columns[0].set_width(left_width);
                    self.mod_list(&mut columns[0]);
                    self.dlc_list(&mut columns[1]);
                });
            });
    }
}

pub fn run() -> Result<()> {
    let mut fonts = FontDefinitions::default();
    let font_path = Path::new(r"C:\Windows\Fonts\msyh.ttc");
    let font =
        fs::read(font_path).with_context(|| format!("加载中文字体 {}", font_path.display()))?;
    fonts
        .font_data
        .insert("microsoft_yahei".into(), FontData::from_owned(font).into());
    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "microsoft_yahei".into());
    fonts
        .families
        .get_mut(&FontFamily::Monospace)
        .unwrap()
        .insert(0, "microsoft_yahei".into());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1040., 680.])
            .with_min_inner_size([820., 540.]),
        ..Default::default()
    };
    eframe::run_native(
        "HOI4 极速启动器",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_fonts(fonts);
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = BG;
            visuals.window_fill = CARD;
            visuals.widgets.noninteractive.bg_fill = CARD;
            visuals.selection.bg_fill = BLUE;
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx.set_visuals(visuals);
            Ok(Box::new(App::new()?))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))
}
