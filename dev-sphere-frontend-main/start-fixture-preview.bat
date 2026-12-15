@echo off
cd /d "%~dp0"
set VITE_DESKTOP_PLATFORM=fixture
npm run dev:desktop-preview -- --port 5175 --strictPort
pause
