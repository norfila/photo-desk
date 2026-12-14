@echo off
rem Compatibility entry point. Double-click Photo Desk.vbs for a console-free launch.
start "" /b "%SystemRoot%\System32\wscript.exe" "%~dp0Photo Desk.vbs" %*
exit /b
