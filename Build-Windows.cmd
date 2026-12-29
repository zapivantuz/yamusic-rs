@echo off
setlocal
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust and Cargo are required: https://rustup.rs/
  echo Install Rust 1.95 or newer with the MSVC toolchain and retry.
  pause
  exit /b 1
)
rustc --version
where link.exe >nul 2>nul
if errorlevel 1 (
  if exist "%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" (
    for /f "usebackq delims=" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do (
      if exist "%%i\VC\Auxiliary\Build\vcvars64.bat" call "%%i\VC\Auxiliary\Build\vcvars64.bat"
    )
  )
)
where link.exe >nul 2>nul
if errorlevel 1 (
  echo Install Visual Studio Build Tools with Desktop development with C++ and Windows SDK.
  pause
  exit /b 1
)
cargo build --locked --release --target x86_64-pc-windows-msvc
if errorlevel 1 (
  echo Build failed. No executable has been delivered.
  pause
  exit /b 1
)
if not exist dist mkdir dist
copy /y "target\x86_64-pc-windows-msvc\release\yamusic-rs.exe" "dist\YaMusic-RS-Plus.exe" >nul
if errorlevel 1 exit /b 1
certutil -hashfile "dist\YaMusic-RS-Plus.exe" SHA256
echo Done: dist\YaMusic-RS-Plus.exe
pause
