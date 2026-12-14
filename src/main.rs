use respect2mania::practice::{practice_chart, write_practice_chart};
use respect2mania::note_design::NoteDesign;
use respect2mania::osk::{custom_skin, write_skin};
use respect2mania::bundle::Archive;
use respect2mania::catalog::{load_catalog, CATEGORIES, CUSTOM_NOTE};
use respect2mania::steam::{find_installation, manual_installation, Installation};
use std::ffi::OsString;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::ExitCode;

const BUNDLE_SLICES_USAGE: &str =
    "用法: respect2mania --bundle-slices <包路径> <条目序号> <偏移> <长度> [<条目序号> <偏移> <长度> ...]";

fn bundle_slices(mut args: impl Iterator<Item = OsString>) -> Result<(), String> {
    let path = args.next().ok_or(BUNDLE_SLICES_USAGE)?;
    let mut archive = Archive::open(Path::new(&path)).map_err(|err| err.to_string())?;
    let parse = |arg: OsString| {
        arg.to_str().and_then(|value| value.parse::<u64>().ok()).ok_or(BUNDLE_SLICES_USAGE)
    };
    let mut ranges = Vec::new();
    while let Some(index) = args.next() {
        let index = usize::try_from(parse(index)?).map_err(|_| BUNDLE_SLICES_USAGE)?;
        let offset = parse(args.next().ok_or(BUNDLE_SLICES_USAGE)?)?;
        let size = parse(args.next().ok_or(BUNDLE_SLICES_USAGE)?)?;
        let entry = archive.entries().get(index).ok_or("UnityFS 条目序号越界。")?;
        if offset.checked_add(size).is_none_or(|end| end > entry.size) {
            return Err("读取范围超出 UnityFS 条目。".into());
        }
        ranges.push((index, offset, size));
    }
    if ranges.is_empty() {
        return Err(BUNDLE_SLICES_USAGE.into());
    }
    let mut output = io::stdout().lock();
    for (index, offset, size) in ranges {
        let mut reader = archive.entry_reader(index).map_err(|err| err.to_string())?;
        reader.seek(SeekFrom::Start(offset)).map_err(|err| err.to_string())?;
        let copied = io::copy(&mut reader.take(size), &mut output).map_err(|err| err.to_string())?;
        if copied != size {
            return Err("UnityFS 条目提前结束。".into());
        }
    }
    output.flush().map_err(|err| err.to_string())
}

fn installation(path: Option<OsString>) -> Result<Installation, String> {
    match path {
        Some(path) => manual_installation(Path::new(&path)).map_err(|err| err.to_string()),
        None => find_installation().ok_or("找不到 DJMAX，请使用 --game <目录> 或 --locate <目录> 指定安装位置。".to_owned()),
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("--version") if args.next().is_none() => {
            println!("Respect2Mania v{} (Rust development build)", env!("CARGO_PKG_VERSION"));
        }
        Some("--locate") => {
            let path = args.next();
            if args.next().is_some() { return Err("用法: respect2mania --locate [目录]".into()); }
            println!("{}", installation(path)?.aa.display());
        }
        Some("--practice-demo") => {
            let keys = args.next().and_then(|s|s.to_str().and_then(|s|s.parse::<usize>().ok())).ok_or("需要 1–10 的键数。")?;
            let path = args.next().ok_or("需要输出路径。")?;
            if args.next().is_some() { return Err("用法: respect2mania --practice-demo <键数> <路径>".into()); }
            let chart = practice_chart(keys).map_err(|e|e.to_string())?;
            println!("{}", write_practice_chart(&chart, Path::new(&path)).map_err(|e|e.to_string())?.display());
        }
        Some("--custom-demo") => {
            let path = args.next().ok_or("--custom-demo 需要输出路径。")?;
            let scale = match args.next() {
                None => 100,
                Some(flag) if flag == "--note-scale" => args.next().and_then(|s| s.to_str().and_then(|s| s.parse::<u8>().ok())).ok_or("--note-scale 需要 50–100 的整数。")?,
                _ => return Err("用法: respect2mania --custom-demo <输出路径> [--note-scale 50–100]".into()),
            };
            if args.next().is_some() { return Err("多余参数。".into()); }
            let design = NoteDesign { scale, ..NoteDesign::default() };
            let skin = custom_skin(&(1..=10).collect::<Vec<_>>(), &design, false).map_err(|err| err.to_string())?;
            let result = write_skin(&skin, Path::new(&path), "Respect2Mania Rust custom demo", "Respect2Mania").map_err(|err| err.to_string())?;
            println!("{}", result.display());
            eprintln!("已生成内置自定义音符样包。完整皮肤导出请使用 Rust 工作台的 --output 命令。");
        }
        Some("--bundle-info") => {
            let path = args.next().ok_or("--bundle-info 需要文件路径。")?;
            if args.next().is_some() { return Err("用法: respect2mania --bundle-info <文件>".into()); }
            let archive = Archive::open(Path::new(&path)).map_err(|err| err.to_string())?;
            println!("UnityFS {} | {} bytes", archive.version, archive.len());
            for entry in archive.entries() {
                println!("{}\t{}\t{}\t{}", entry.offset, entry.size, entry.flags, entry.name);
            }
        }
        Some("--bundle-slices") => bundle_slices(args)?,
        Some("--list") => {
            let path = match args.next() {
                None => None,
                Some(flag) if flag == "--game" => Some(args.next().ok_or("--game 需要目录。")?),
                _ => return Err("用法: respect2mania --list [--game <目录>]".into()),
            };
            if args.next().is_some() { return Err("用法: respect2mania --list [--game <目录>]".into()); }
            let found = installation(path)?;
            let catalog = load_catalog(&found.aa).map_err(|err| err.to_string())?;
            println!("DJMAX · {}", found.game_directory().display());
            for (category, label) in CATEGORIES {
                let entries = &catalog[category];
                println!("{} ({})", label, entries.len() + usize::from(category == "note"));
                if category == "note" { println!("  {CUSTOM_NOTE} (custom)"); }
                for asset in entries { println!("  {}", asset.name); }
            }
            eprintln!("工作台的 --list 命令也会列出本机音效。");
        }
        None | Some("--help") => {
            println!("Respect2Mania Rust 开发探针\n--version\n--locate [游戏、aa 或 Steam 目录]\n--list [--game <目录>]\n--bundle-info <文件>\n{BUNDLE_SLICES_USAGE}\n--custom-demo <输出路径> [--note-scale 50–100]\n--practice-demo <键数> <输出路径>\n完整皮肤导出和预览请使用 Rust 工作台。");
        }
        _ => return Err("未知或无效参数；请使用 --help。".into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
