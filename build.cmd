@echo off
setlocal
cd /d "%~dp0"
rem Native Rust build. Cached dependencies are used unless -Online is requested.
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build-rust.ps1" -Package %*
exit /b %errorlevel%
