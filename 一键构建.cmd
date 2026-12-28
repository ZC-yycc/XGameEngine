@echo off
setlocal DisableDelayedExpansion
rem Keep this file ASCII-only. Use XGAME_NO_PAUSE=1 in CI.
set "PS1=%~dp0tools\build-release.ps1"
if not exist "%PS1%" (
    echo Missing tools\build-release.ps1
    set "EXITCODE=1"
    goto finish
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%PS1%" %*
set "EXITCODE=%ERRORLEVEL%"
:finish
if "%EXITCODE%"=="0" (
    echo XGC build succeeded.
) else (
    echo XGC build FAILED with exit code %EXITCODE%.
)
if not defined XGAME_NO_PAUSE pause
endlocal & exit /b %EXITCODE%
