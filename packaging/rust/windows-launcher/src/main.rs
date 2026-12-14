#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("Build the Respect2Mania launcher for x86_64-pc-windows-gnu.");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(windows)]
mod windows {
    use std::{
        env,
        ffi::OsString,
        fs,
        io::{self, Cursor},
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        process::{self, Command},
        time::{SystemTime, UNIX_EPOCH},
    };
    use windows_sys::Win32::{
        System::{
            Console::{AttachConsole, ATTACH_PARENT_PROCESS},
            Threading::CREATE_NO_WINDOW,
        },
        UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
    };

    const WORKBENCH: &str = "Respect2Mania-workbench.exe";
    const PAYLOAD: &[u8] = include_bytes!(env!("R2M_WINDOWS_PAYLOAD"));
    const PAYLOAD_HASH: &str = env!("R2M_WINDOWS_PAYLOAD_HASH");

    pub fn main() {
        let arguments: Vec<_> = env::args_os().skip(1).collect();
        let has_console =
            !arguments.is_empty() && unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0;
        match run(&arguments) {
            Ok(code) => process::exit(code),
            Err(error) => {
                let message = format!("Respect2Mania could not start.\n{error}");
                eprintln!("{message}");
                if !has_console && arguments.is_empty() {
                    let message: Vec<_> = message.encode_utf16().chain(Some(0)).collect();
                    let title: Vec<_> = "Respect2Mania".encode_utf16().chain(Some(0)).collect();
                    unsafe {
                        MessageBoxW(
                            std::ptr::null_mut(),
                            message.as_ptr(),
                            title.as_ptr(),
                            MB_OK | MB_ICONERROR,
                        );
                    }
                }
                process::exit(1);
            }
        }
    }

    fn run(arguments: &[OsString]) -> io::Result<i32> {
        if arguments.first().is_some_and(|value| value == "--extract") {
            let [_, directory] = arguments else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Use --extract <new directory>.",
                ));
            };
            let directory = Path::new(directory);
            fs::create_dir(directory)?;
            if let Err(error) = extract(directory) {
                let _ = fs::remove_dir_all(directory);
                return Err(error);
            }
            return Ok(0);
        }
        let directory = installed_payload()?;
        let mut child = Command::new(directory.join(WORKBENCH));
        child.args(arguments);
        if arguments.is_empty() {
            child.creation_flags(CREATE_NO_WINDOW);
        }
        Ok(child.status()?.code().unwrap_or(1))
    }

    fn installed_payload() -> io::Result<PathBuf> {
        let local_app_data = env::var_os("LOCALAPPDATA").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Windows Local AppData was not found.",
            )
        })?;
        let cache = PathBuf::from(local_app_data)
            .join("Respect2Mania")
            .join("runtime");
        let installed = cache.join(PAYLOAD_HASH);
        if installed.join(WORKBENCH).is_file() {
            return Ok(installed);
        }
        fs::create_dir_all(&cache)?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let staging = cache.join(format!("install-{}-{time}", process::id()));
        fs::create_dir(&staging)?;
        let result = extract(&staging).and_then(|()| match fs::rename(&staging, &installed) {
            Err(_) if installed.join(WORKBENCH).is_file() => Ok(()),
            result => result,
        });
        if staging.exists() {
            let _ = fs::remove_dir_all(&staging);
        }
        result.map(|()| installed)
    }

    fn extract(target: &Path) -> io::Result<()> {
        let mut bytes = Vec::new();
        let options = lzma_rs::decompress::Options {
            memlimit: Some(16 * 1024 * 1024),
            ..Default::default()
        };
        lzma_rs::lzma_decompress_with_options(&mut Cursor::new(PAYLOAD), &mut bytes, &options)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            let name = entry.enclosed_name().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "Invalid embedded file name.")
            })?;
            let path = target.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)?;
            io::copy(&mut entry, &mut output)?;
        }
        Ok(())
    }
}
