use anyhow::{bail, ensure, Context, Result};
use regex::Regex;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::LazyLock,
};

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\A(?:\s+|#[^\r\n]*|"(?:\\[^\r\n]|[^"\\\r\n])*"|[={} ]|[^\s#"={}]+)"#).unwrap()
});

#[derive(Default)]
pub struct Descriptor<'a> {
    pub name: &'a str,
    pub path: Option<&'a str>,
    pub archive: Option<&'a str>,
    pub picture: Option<&'a str>,
    pub dependencies: Vec<&'a str>,
    pub name_zh: Option<&'a str>,
    pub chinese_name: Option<&'a str>,
    pub description: Option<&'a str>,
}

impl<'a> Descriptor<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        let mut tokens = Vec::new();
        let mut rest = text.trim_start_matches('\u{feff}');
        while !rest.is_empty() {
            let token = TOKEN
                .find(rest)
                .context("描述文件中存在非法字符或未闭合的引号")?;
            let value = token.as_str();
            rest = &rest[token.end()..];
            if !value.starts_with('#') && !value.trim().is_empty() {
                tokens.push(value);
            }
        }
        let mut tokens = tokens.into_iter();
        let mut result = Self::default();
        while let Some(key) = tokens.next() {
            ensure!(tokens.next() == Some("="), "{key} 缺少等号");
            let value = tokens.next().with_context(|| format!("{key} 缺少值"))?;
            if value == "{" {
                ensure!(
                    !matches!(
                        key,
                        "name" | "path" | "archive" | "picture" | "name_zh" | "chinese_name" | "description"
                    ),
                    "{key} 需要文本值"
                );
                let mut depth = 1;
                for token in tokens.by_ref() {
                    match token {
                        "{" => depth += 1,
                        "}" => depth -= 1,
                        value if key == "dependencies" => result.dependencies.push(scalar(value)?),
                        _ => (),
                    }
                    if depth == 0 {
                        break;
                    }
                    ensure!(
                        key != "dependencies" || depth == 1,
                        "dependencies 不允许嵌套"
                    );
                }
                ensure!(depth == 0, "{key} 的列表未闭合");
            } else {
                let value = scalar(value)?;
                match key {
                    "name" => result.name = value,
                    "path" => result.path = Some(value),
                    "archive" => result.archive = Some(value),
                    "picture" => result.picture = Some(value),
                    "name_zh" => result.name_zh = Some(value),
                    "chinese_name" => result.chinese_name = Some(value),
                    "description" => result.description = Some(value),
                    "dependencies" => bail!("dependencies 需要列表"),
                    _ => (),
                }
            }
        }
        ensure!(!result.name.is_empty(), "描述文件缺少 name");
        Ok(result)
    }
}

fn scalar(token: &str) -> Result<&str> {
    ensure!(!matches!(token, "{" | "}" | "="), "非法文本值 {token}");
    Ok(token
        .strip_prefix('"')
        .map_or(token, |text| &text[..text.len() - 1]))
}

/// 提取模组中文名；文件系统路径可为 `.mod`、目录或 `.zip` 文件。
pub fn extract_chinese_name(path: &Path, root: &Path) -> Result<Option<String>> {
    let text = fs::read_to_string(path).with_context(|| format!("读取 {}", path.display()))?;
    let descriptor = Descriptor::parse(&text)?;
    if let Some(name) = direct_chinese_name(&descriptor) {
        return Ok(Some(name.to_owned()));
    }
    if let Some(archive) = descriptor.archive {
        let archive = root.join(archive);
        if archive.try_exists()? {
            if let Some(name) = chinese_name_from_zip(&archive, descriptor.name)? {
                return Ok(Some(name));
            }
        }
    }
    if let Some(mod_path) = descriptor.path {
        let dir = root.join(mod_path);
        if dir.try_exists()? {
            if let Some(name) = chinese_name_from_dir(&dir, descriptor.name)? {
                return Ok(Some(name));
            }
        }
    }
    Ok(descriptor
        .description
        .filter(|text| contains_chinese(text))
        .map(str::to_owned))
}

fn direct_chinese_name<'a>(descriptor: &'a Descriptor<'a>) -> Option<&'a str> {
    descriptor
        .name_zh
        .filter(|s| contains_chinese(s))
        .or(descriptor.chinese_name.filter(|s| contains_chinese(s)))
        .or_else(|| {
            descriptor
                .name
                .chars()
                .any(is_chinese)
                .then_some(descriptor.name)
        })
}

fn chinese_name_from_dir(dir: &Path, original: &str) -> Result<Option<String>> {
    let descriptor_path = dir.join("descriptor.mod");
    let text = if descriptor_path.is_file() {
        Some(
            fs::read_to_string(&descriptor_path)
                .with_context(|| format!("读取 {}", descriptor_path.display()))?,
        )
    } else {
        None
    };
    let descriptor = text.as_deref().map(Descriptor::parse).transpose()?;
    if let Some(descriptor) = descriptor.as_ref() {
        if let Some(name) = direct_chinese_name(descriptor) {
            return Ok(Some(name.to_owned()));
        }
    }
    if let Some(name) = localization_from_dir(dir, original)? {
        return Ok(Some(name));
    }
    Ok(descriptor.and_then(|d| {
        d.description
            .filter(|text| contains_chinese(text))
            .map(str::to_owned)
    }))
}

fn localization_from_dir(dir: &Path, original: &str) -> Result<Option<String>> {
    for path in files(&dir.join("localisation/simp_chinese"), "yml", false)? {
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("_l_simp_chinese.yml")
        {
            let text =
                fs::read_to_string(&path).with_context(|| format!("读取 {}", path.display()))?;
            if let Some(name) = parse_localized_name(&text, original) {
                return Ok(Some(name));
            }
        }
    }
    Ok(None)
}

fn chinese_name_from_zip(path: &Path, original: &str) -> Result<Option<String>> {
    let mut archive = zip::ZipArchive::new(fs::File::open(path)?)
        .with_context(|| format!("读取 ZIP {}", path.display()))?;
    let mut names: Vec<_> = archive
        .file_names()
        .filter(|name| {
            *name == "descriptor.mod"
                || name.starts_with("localisation/simp_chinese/")
                    && name.ends_with("_l_simp_chinese.yml")
        })
        .map(str::to_owned)
        .collect();
    names.sort();
    let mut description = None;
    let mut filename = None;
    for name in names {
        let mut text = String::new();
        archive
            .by_name(&name)?
            .take(8 * 1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        ensure!(text.len() <= 8 * 1024 * 1024, "ZIP 元数据过大：{name}");
        if name == "descriptor.mod" {
            let data = Descriptor::parse(&text)?;
            if let Some(title) = direct_chinese_name(&data) {
                return Ok(Some(title.to_owned()));
            }
            description = data
                .description
                .filter(|text| contains_chinese(text))
                .map(str::to_owned);
        } else if let Some(title) = parse_localized_name(&text, original) {
            return Ok(Some(title));
        } else if filename.is_none() {
            filename = name
                .rsplit('/')
                .next()
                .and_then(|s| s.strip_suffix("_l_simp_chinese.yml"))
                .filter(|s| contains_chinese(s))
                .map(str::to_owned);
        }
    }
    Ok(filename.or(description))
}

fn parse_localized_name(text: &str, original: &str) -> Option<String> {
    let normalized = original
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let title_key = format!("{normalized}_name");
    for line in text.lines() {
        let Some((key, value)) = line
            .trim_start_matches(char::from_u32(0xfeff).unwrap())
            .trim()
            .split_once(':')
        else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if !matches!(key.as_str(), "name" | "mod_name" | "mod_title")
            && key != normalized
            && key != title_key
        {
            continue;
        }
        let Some((_, quoted)) = value.split_once('"') else {
            continue;
        };
        if let Some((title, _)) = quoted.rsplit_once('"') {
            if contains_chinese(title) {
                return Some(title.to_owned());
            }
        }
    }
    None
}

fn contains_chinese(text: &str) -> bool {
    text.chars().any(is_chinese)
}

fn is_chinese(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

pub fn files(dir: &Path, extension: &str, nested: bool) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).with_context(|| format!("扫描 {}", dir.display())),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if nested {
            if path.metadata()?.is_dir() {
                paths.extend(files(&path, extension, false)?);
            }
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
            && path.metadata()?.is_file()
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}
