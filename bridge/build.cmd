@echo off
setlocal
cd /d "%~dp0.."
cargo build --locked --release --jobs 2
exit /b %errorlevel%
