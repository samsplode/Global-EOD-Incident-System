@echo off
setlocal
where link.exe >nul 2>nul
if not errorlevel 1 goto build

set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" goto missing_build_tools

for /f "usebackq tokens=*" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSINSTALL=%%i"
if not defined VSINSTALL goto missing_build_tools

set "VSDEVCMD=%VSINSTALL%\Common7\Tools\VsDevCmd.bat"
if not exist "%VSDEVCMD%" goto missing_build_tools
call "%VSDEVCMD%" -arch=x64 -host_arch=x64
if errorlevel 1 exit /b %ERRORLEVEL%

:build
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-desktop-windows.ps1" %*
exit /b %ERRORLEVEL%

:missing_build_tools
echo Visual Studio C++ Build Tools and the Windows SDK are required.
echo Install the "Desktop development with C++" workload, then run this script again.
exit /b 1
