@echo off
setlocal
if not defined MIRROR_WSL_DISTRO set "MIRROR_WSL_DISTRO=Ubuntu"
if defined MIRROR_WSL_USER (
  wsl.exe --distribution "%MIRROR_WSL_DISTRO%" --user "%MIRROR_WSL_USER%" --cd "%~dp0." --exec bash ./launch-wsl.sh
) else (
  wsl.exe --distribution "%MIRROR_WSL_DISTRO%" --cd "%~dp0." --exec bash ./launch-wsl.sh
)
if errorlevel 1 (
  echo.
  echo Mirror could not open. See README.txt for WSL setup and troubleshooting.
  pause
)
