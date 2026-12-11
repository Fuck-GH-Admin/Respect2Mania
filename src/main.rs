use respect2mania::steam::{find_installation, manual_installation};
use std::path::Path;
use std::process::ExitCode;

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(|arg| arg.to_str()) {
        Some("--version") if args.next().is_none() => {
            println!("Respect2Mania v{} (Rust development build)", env!("CARGO_PKG_VERSION"));
        }
        Some("--locate") => {
            let installation = match args.next() {
                None => find_installation().ok_or("找不到 DJMAX，请使用 --locate <目录> 指定安装位置。".to_owned())?,
                Some(path) if args.next().is_none() => manual_installation(Path::new(&path))
                    .map_err(|err| err.to_string())?,
                _ => return Err("用法: respect2mania --locate [目录]".into()),
            };
            println!("{}", installation.aa.display());
        }
        None | Some("--help") => {
            println!("Respect2Mania Rust 开发版本\n--version\n--locate [游戏、aa 或 Steam 目录]\n当前仅提供资源定位；预览和 OSK 导出尚未迁移。");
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
