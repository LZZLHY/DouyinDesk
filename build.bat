@echo off
setlocal EnableExtensions
pushd "%~dp0" || exit /b 1
if defined VSCMD_VER goto :compile
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" goto :compile
for /f "usebackq tokens=*" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSROOT=%%i"
if not defined VSROOT goto :compile
call "%VSROOT%\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
set "CMAKEROOT=%VSROOT%\Common7\IDE\CommonExtensions\Microsoft\CMake"
set "PATH=%CMAKEROOT%\CMake\bin;%CMAKEROOT%\Ninja;%PATH%"
:compile
if "%~1"=="" (
    if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%LOCALAPPDATA%\DouyinDeskBuilds\target"
    set "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=-C target-feature=+crt-static"
    cargo build --release --locked --bin DouyinDesk --target x86_64-pc-windows-msvc
    if errorlevel 1 exit /b 1
    cargo run --release --locked --example package --target x86_64-pc-windows-msvc
) else (
    cargo %*
)
set "RC=%ERRORLEVEL%"
popd
exit /b %RC%
