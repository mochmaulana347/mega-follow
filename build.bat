@echo off
title Mega Follow - Build
cd /d "%~dp0"
cargo build --release
if errorlevel 1 (
  echo GAGAL. Pasang Rust dari rustup.rs dulu.
  pause
  exit /b 1
)
echo Berhasil: target\release\mega-follow.exe
pause
