use respect2mania::practice::{practice_chart, write_practice_chart};
use respect2mania::note_design::NoteDesign;
use respect2mania::osk::{custom_skin, write_skin};
use respect2mania::bundle::Archive;
use respect2mania::catalog::{load_catalog, CATEGORIES, CUSTOM_NOTE};
use respect2mania::steam::{find_installation, manual_installation, Installation};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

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
            eprintln!("开发版自定义音符样包，不包含 DJMAX 游戏素材；完整导出尚未迁移。");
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
            eprintln!("Rust 开发版本：音效、预览与 OSK 导出尚未迁移。");
        }
        None | Some("--help") => {
            println!("Respect2Mania Rust 开发版本\n--version\n--locate [游戏、aa 或 Steam 目录]\n--list [--game <目录>]\n--bundle-info <文件>\n--custom-demo <输出路径> [--note-scale 50–100]\n--practice-demo <键数> <输出路径>\n当前提供资源定位、皮肤目录枚举、UnityFS 目录读取和自定义音符 OSK 样包；完整游戏素材导出、音效和预览尚未迁移。");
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
