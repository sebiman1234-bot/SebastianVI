@echo off
setlocal EnableExtensions DisableDelayedExpansion
if not "%~1"=="" if /i not "%~1"=="pareto-residency" (
  echo Usage: Play-Darner.cmd pareto-residency 1>&2
  exit /b 2
)
if not defined DARNER_GAME_DIR set "DARNER_GAME_DIR=%~dp0..\NVIDIA.Xbox.v1.0.2.1"
if not exist "%DARNER_GAME_DIR%\game_scarlett_master.exe" (
  echo Set DARNER_GAME_DIR to your own dump folder containing game_scarlett_master.exe. 1>&2
  exit /b 2
)
set "runner=%~dp0darner-3d-rtx-pareto-residency.exe"
if not exist "%runner%" set "runner=%~dp0target\release\darner.exe"
if not exist "%runner%" (
  echo Extract the Windows release or run cargo build --release --locked -p darner. 1>&2
  exit /b 2
)
if not defined DARNER_AMBIENT_AIR set "DARNER_AMBIENT_AIR=1.5"
if not defined DARNER_CACHE_DIR if defined DARNER_HOME set "DARNER_CACHE_DIR=%DARNER_HOME%\cache-pareto"
if not defined DARNER_CACHE_DIR set "DARNER_CACHE_DIR=%LOCALAPPDATA%\Darner\cache-pareto"
if not defined DARNER_TEXTURE_NO_WAIT set "DARNER_TEXTURE_NO_WAIT=1"
if not defined DARNER_RELAY set "DARNER_RELAY=2"
if not defined DARNER_WIDE_BACK set "DARNER_WIDE_BACK=1"
if not defined DARNER_CARD_REHASH_RUNS set "DARNER_CARD_REHASH_RUNS=1"
if not defined DARNER_JOIN_COPIES set "DARNER_JOIN_COPIES=1"
if not defined DARNER_INDIRECT_WINDOW set "DARNER_INDIRECT_WINDOW=1"
if not defined DARNER_RELAY_COPY set "DARNER_RELAY_COPY=1"
if not defined DARNER_CARD_STEPS set "DARNER_CARD_STEPS=2"
if not defined DARNER_INDIRECT_BATCH set "DARNER_INDIRECT_BATCH=2"
if not defined DARNER_MAP_THREADS set "DARNER_MAP_THREADS=1"
if not defined DARNER_CARD_AWAKE set "DARNER_CARD_AWAKE=0"
if not defined DARNER_SHOW_AFTER set "DARNER_SHOW_AFTER=1"
if not defined DARNER_AMBIENT set "DARNER_AMBIENT=0.8"
if not defined DARNER_THIN set "DARNER_THIN=1"
if not defined DARNER_JOIN_PARTS set "DARNER_JOIN_PARTS=8"
if not defined DARNER_UPLOAD_AHEAD set "DARNER_UPLOAD_AHEAD=1"
if not defined DARNER_LEVELS_ON_DEMAND set "DARNER_LEVELS_ON_DEMAND=1"
if not defined DARNER_CARD_BUFFERS_MIN_KB set "DARNER_CARD_BUFFERS_MIN_KB=64"
if not defined DARNER_LOG if not defined RUST_LOG set "DARNER_LOG=warn"
"%runner%" run "%DARNER_GAME_DIR%\game_scarlett_master.exe" --console series-s --execute
exit /b %errorlevel%
