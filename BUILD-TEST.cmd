@echo off
setlocal
cd /d "%~dp0"
where cargo >nul 2>nul || (
    echo Rust Cargo not found. Install the same Windows Rust toolchain as the previous build.
    pause
    exit /b 1
)
cargo test --locked --lib
if errorlevel 1 goto failed
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0make-release.ps1"
if errorlevel 1 goto failed
echo.
echo Build successful. Install wheel_gearbox.dll from the newest zip in dist.
pause
exit /b 0
:failed
echo.
echo Build or tests failed. Please send the full console output.
pause
exit /b 1
