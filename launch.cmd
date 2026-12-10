@echo off
setlocal
pushd "%~dp0"
if errorlevel 1 exit /b 1

set "SKIN_PY=.venv-win\Scripts\python.exe"
if exist "%SKIN_PY%" goto dependencies

where uv >nul 2>&1
if not errorlevel 1 goto create_uv
where py >nul 2>&1
if errorlevel 1 goto python_path
py -3.13 -c "import sys" >nul 2>&1
if errorlevel 1 goto python_path
py -3.13 -m venv .venv-win
if errorlevel 1 goto failure
goto dependencies

:python_path
python -c "import sys; assert sys.version_info[:2] == (3, 13)" >nul 2>&1
if errorlevel 1 goto python_missing
python -m venv .venv-win
if errorlevel 1 goto failure
goto dependencies

:create_uv
uv venv --python 3.13 .venv-win
if errorlevel 1 goto failure

:dependencies
"%SKIN_PY%" -c "import UnityPy, PIL, PySide6.QtWidgets, miniaudio, av" >nul 2>&1
if not errorlevel 1 goto run
where uv >nul 2>&1
if errorlevel 1 goto pip
uv pip install --python "%SKIN_PY%" -r requirements.txt
if errorlevel 1 goto failure
goto run

:pip
"%SKIN_PY%" -m pip install -r requirements.txt
if errorlevel 1 goto failure

:run
"%SKIN_PY%" app.py %*
if errorlevel 1 goto failure
popd
exit /b 0

:python_missing
echo Install 64-bit Python 3.13 or uv before starting DJMAX Skin Studio.
goto finish_error

:failure
echo DJMAX Skin Studio could not start. See the details above.

:finish_error
if "%~1"=="" pause
popd
exit /b 1
