@echo off
chcp 65001 >nul
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust is not installed. Download rustup-init.exe from https://rustup.rs , install it, then run this file again.
  pause
  exit /b 1
)
echo Building... (first time takes a few minutes)
cargo build --release
if errorlevel 1 (
  echo.
  echo Build failed. Copy the error text above and send it to Claude.
  pause
  exit /b 1
)
if not exist dist mkdir dist
copy /y target\release\order-system.exe dist\order-system.exe >nul
echo.
echo Done. Your program is: %~dp0dist\order-system.exe
echo Copy that single file anywhere and double-click it.
pause
