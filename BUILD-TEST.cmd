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
echo Build successful. The newest zip is in dist.
echo   jaxe:    copy wheel_gearbox.dll into bin\mods
echo   WingVIn: copy the folder WingVIn\wheel_gearbox into its mods folder
pause
exit /b 0
:failed
echo.
echo Build or tests failed. Please send the full console output.
pause
exit /b 1
