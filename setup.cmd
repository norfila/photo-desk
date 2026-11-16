@echo off
rem Explicit offline Rust build. Details are written to the temporary build log.
rem No Python environment or toolchain installation is performed.
start "" /b "%SystemRoot%\System32\wscript.exe" "%~dp0Photo viewer.vbs" --build-native %*
exit /b
