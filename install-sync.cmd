@echo off
rem Builds and starts the SubCast sync service, then shows its token. Run it again after an update.
cd /d "%~dp0"
docker compose -f crates\subcast-sync\compose.yaml up -d --build
if errorlevel 1 goto failed
echo.
echo Enter this token on the Sync page of SubCast, with the address http://%COMPUTERNAME%:8090
echo.
docker exec subcast-sync subcast-sync token
echo.
pause
exit /b 0
:failed
echo.
echo It did not start. Is Docker Desktop running?
pause
exit /b 1
