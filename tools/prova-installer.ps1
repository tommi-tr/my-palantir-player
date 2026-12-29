# Installa in silenzio, controlla file e registro, avvia il programma, poi disinstalla.
$ErrorActionPreference = 'Stop'
$app = "$env:LOCALAPPDATA\Programs\Palantir"
function Check($ok, $what) { if (-not $ok) { throw "Non va: $what" }; Write-Host "ok: $what" }
$p = Start-Process dist/Palantir-Setup.exe '/SILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH' -PassThru -Wait
Check ($p.ExitCode -eq 0) 'installazione silenziosa'
Check (Test-Path "$app\palantir.exe") 'palantir.exe'
Check (Test-Path "$app\libmpv-2.dll") 'libmpv-2.dll'
Start-Sleep 4
$run = Get-Process palantir -ErrorAction SilentlyContinue
Check $run 'riavvio dopo un aggiornamento'
$k = 'HKCU:\Software\Classes'
Check ((Get-Item "$k\.jpg\OpenWithProgids").GetValueNames() -contains 'Palantir.Image') 'jpg in "Apri con"'
Check ((Get-ItemProperty "$k\Palantir.Video\shell\open\command").'(default)' -like '*palantir.exe" "%1"') 'comando per i video'
# Un aggiornamento con il programma aperto deve chiuderlo e sostituirlo.
$p = Start-Process dist/Palantir-Setup.exe '/SILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH' -PassThru -Wait
Check ($p.ExitCode -eq 0) 'aggiornamento a programma aperto'
Start-Sleep 4
$new = Get-Process palantir -ErrorAction SilentlyContinue
Check ($new -and $new.Id -ne $run.Id) 'nuova copia avviata'
$new | Stop-Process -Force
Start-Process "$app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES' -Wait
Start-Sleep 3
Check (-not (Test-Path "$app\palantir.exe")) 'disinstallazione'
Check (-not (Test-Path "$k\Palantir.Image")) 'registro ripulito'
