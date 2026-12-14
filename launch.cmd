@echo off
setlocal
pushd "%~dp0"
if errorlevel 1 exit /b 1

if not defined RUSTUP_TOOLCHAIN set "RUSTUP_TOOLCHAIN=1.99.0"
if not defined MINIAUDIO_DIR set "MINIAUDIO_DIR=%CD%\build\miniaudio-source"
if not defined FFMPEG_DIR set "FFMPEG_DIR=%CD%\build\ffmpeg-windows\install"
if not defined CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER set "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=gcc.exe"

if not exist "%MINIAUDIO_DIR%\miniaudio.h" (
    echo Set MINIAUDIO_DIR to the source prepared by packaging/rust/prepare-miniaudio.sh.
    goto failure
)
if not exist "%FFMPEG_DIR%\bin\avcodec-62.dll" (
    echo Set FFMPEG_DIR to the Windows installation from packaging/rust/ffmpeg-minimal-windows.sh.
    goto failure
)
set "PATH=%FFMPEG_DIR%\bin;%PATH%"
cargo run --release --locked --target x86_64-pc-windows-gnu --features video --manifest-path rust-gui/Cargo.toml -- %*
if errorlevel 1 goto failure
popd
exit /b 0

:failure
echo See docs/rust-distribution.md for the Windows development setup.
if "%~1"=="" pause
popd
exit /b 1
