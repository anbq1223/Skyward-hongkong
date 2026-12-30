@echo off
setlocal
set "PYTHONUTF8=1"
if exist "%~dp0.venv\Scripts\python.exe" (
    "%~dp0.venv\Scripts\python.exe" -B "%~dp0scripts\package.py" %*
) else (
    python -B "%~dp0scripts\package.py" %*
)
exit /b %errorlevel%
