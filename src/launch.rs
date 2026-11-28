use anyhow::{ensure, Context, Result};
use regex::bytes::RegexSet;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Seek, SeekFrom, Write},
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

pub fn run(executable: &Path, args: &[String], data_dir: &Path, filters: &RegexSet) -> Result<()> {
    let game_dir = executable.parent().unwrap();
    let appid = game_dir.join("steam_appid.txt");
    match File::create_new(&appid) {
        Ok(mut file) => file
            .write_all(b"394360\n")
            .context("写入 steam_appid.txt")?,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
        Err(err) => return Err(err).context("创建 steam_appid.txt"),
    }
    let logs = data_dir.join("logs");
    fs::create_dir_all(&logs).context("创建 logs 目录")?;
    let input = logs.join("error.log");
    let mut output =
        BufWriter::new(File::create(logs.join("clean_error.log")).context("创建 clean_error.log")?);
    let mut child = Command::new(executable)
        .args(args)
        .current_dir(game_dir)
        .spawn()
        .with_context(|| format!("启动 {}", executable.display()))?;
    let mut offset = 0;
    let mut line = Vec::new();
    loop {
        let status = child.try_wait().context("获取游戏进程状态")?;
        drain(
            &input,
            &mut output,
            filters,
            &mut offset,
            &mut line,
            status.is_some(),
        )
        .context("清洗 error.log")?;
        output.flush().context("刷新 clean_error.log")?;
        if let Some(status) = status {
            ensure!(status.success(), "游戏异常退出：{status}");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn drain(
    path: &Path,
    output: &mut impl Write,
    filters: &RegexSet,
    offset: &mut u64,
    line: &mut Vec<u8>,
    finished: bool,
) -> io::Result<()> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            *offset = 0;
            return Ok(());
        }
        Err(err) => return Err(err),
    };
    if file.metadata()?.len() < *offset {
        *offset = 0;
    }
    let mut reader = BufReader::new(file);
    reader.seek(SeekFrom::Start(*offset))?;
    loop {
        line.clear();
        let count = reader.read_until(b'\n', line)?;
        if count == 0 || (!finished && !line.ends_with(b"\n")) {
            break;
        }
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        if !filters.is_match(text) {
            output.write_all(line)?;
        }
        *offset += count as u64;
    }
    Ok(())
}
