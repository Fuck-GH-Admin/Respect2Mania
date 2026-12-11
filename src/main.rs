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
            println!("Respect2Mania Rust 开发版本\n--version\n--locate [游戏、aa 或 Steam 目录]\n--list [--game <目录>]\n--bundle-info <文件>\n当前仅提供资源定位及皮肤目录枚举；音效、预览和 OSK 导出尚未迁移。");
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
