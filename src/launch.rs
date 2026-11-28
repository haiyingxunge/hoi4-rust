use anyhow::{ensure, Context, Result};
use regex::bytes::RegexSet;
use std::{
    io::{self, BufRead, BufReader, BufWriter, Seek, Write},
    path::Path,
    process::{self, Command},
    thread,
    time::Duration,
};

/// 写 steam_appid.txt、建 logs 目录与 clean_error.log，启动游戏。
/// 返回子进程句柄（供 GUI 主线程轮询）和已建好的 clean_error.log 写入器。
pub fn start(
    executable: &Path,
    args: &[String],
    data_dir: &Path,
) -> Result<(process::Child, BufWriter<std::fs::File>)> {
    let game_dir = executable.parent().unwrap_or(Path::new("."));
    let appid_file = game_dir.join("steam_appid.txt");
    match std::fs::File::create_new(&appid_file) {
        Ok(mut file) => {
            file
                .write_all(b"394360\n")
                .with_context(|| format!("写入 {}", appid_file.display()))?;
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => (),
        Err(err) => return Err(err).context("创建 steam_appid.txt"),
    }
    // steam_appid.txt 只对原生 Steam API 生效；Cream 这类模拟器优先读 SteamAppId/SteamGameId 环境变量，
    // 否则会回落到 cream_api.ini 里最后一个 [steam] 段（本例是 Imperator 的 859580），导致 DLC 全部判为未拥有。
    let appid = std::fs::read_to_string(&appid_file)
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "394360".to_owned());
    let logs = data_dir.join("logs");
    std::fs::create_dir_all(&logs).context("创建 logs 目录")?;
    let clean = std::fs::File::create(logs.join("clean_error.log"))?;
    let child = Command::new(executable)
        .args(args.iter().map(|a| a.as_str()))
        .env("SteamAppId", &appid)
        .env("SteamGameId", &appid)
        .current_dir(game_dir)
        .spawn()
        .with_context(|| format!("启动 {}", executable.display()))?;
    Ok((child, BufWriter::new(clean)))
}

/// 从偏移量起，把 error.log 新增且未被过滤的行追加到 out。
/// finished 为 true（进程已退出）时读至文件末尾，false（仍在运行）时读到最后一个完整行。
pub fn drain(
    input: &Path,
    out: &mut BufWriter<std::fs::File>,
    filters: &RegexSet,
    offset: &mut u64,
    finished: bool,
) -> io::Result<()> {
    let file = match std::fs::File::open(input) {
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
    reader.seek(io::SeekFrom::Start(*offset))?;
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = reader.read_until(b'\n', &mut line)?;
        if count == 0 || (!finished && !line.ends_with(b"\n")) {
            break;
        }
        let mut len = line.len();
        while len > 0 && (line[len - 1] == b'\n' || line[len - 1] == b'\r') {
            len -= 1;
        }
        if !filters.is_match(&line[..len]) {
            out.write_all(&line)?;
        }
        *offset += count as u64;
    }
    Ok(())
}

/// 命令行启动：启动并阻塞等待游戏退出。
pub fn run(
    executable: &Path,
    args: &[String],
    data_dir: &Path,
    filters: &RegexSet,
) -> Result<()> {
    let (mut child, mut clean_out) = start(executable, args, data_dir)?;
    let input = data_dir.join("logs/error.log");
    let mut offset = 0u64;
    loop {
        match child.try_wait()? {
            Some(status) => {
                drain(&input, &mut clean_out, filters, &mut offset, true)?;
                clean_out.flush()?;
                ensure!(status.success(), "游戏异常退出：{status}");
                return Ok(());
            }
            None => {
                drain(&input, &mut clean_out, filters, &mut offset, false)?;
                clean_out.flush()?;
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
