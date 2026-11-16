@echo off
rem Compatibility entry point. Double-click Photo viewer.vbs for a console-free launch.
start "" /b "%SystemRoot%\System32\wscript.exe" "%~dp0Photo viewer.vbs" %*
exit /b
