@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0setup_janua.ps1"
set "setup_exit_code=%errorlevel%"
pause
exit /b %setup_exit_code%
