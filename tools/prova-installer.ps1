# Installa in silenzio, controlla file e registro, avvia il programma, poi disinstalla.
$ErrorActionPreference = 'Stop'
$app = "$env:LOCALAPPDATA\Programs\Palantir"
function Check($ok, $what) { if (-not $ok) { throw "Non va: $what" }; Write-Host "ok: $what" }
# Non `-Wait`: aspetterebbe anche il programma riavviato dall'installer.
function Setup($lang) {
  $p = Start-Process dist/Palantir-Setup.exe "/SILENT /SUPPRESSMSGBOXES /NORESTART /RELAUNCH /LANG=$lang" -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(90000)) { throw "L'installer non termina" }
  $p
}
function Words($kind, $about, $what) {
  Check ((Get-ItemProperty 'HKCU:\Software\Classes\Palantir.Image').'(default)' -eq $kind) "tipo di file in $what"
  Check ((Get-ItemProperty 'HKCU:\Software\Palantir\Capabilities').ApplicationDescription -like $about) "descrizione in $what"
}
$p = Setup en
Check ($p.ExitCode -eq 0) 'installazione silenziosa'
Check (Test-Path "$app\palantir.exe") 'palantir.exe'
Check (Test-Path "$app\libmpv-2.dll") 'libmpv-2.dll'
Start-Sleep 4
$run = Get-Process palantir -ErrorAction SilentlyContinue
Check $run 'riavvio dopo un aggiornamento'
$k = 'HKCU:\Software\Classes'
Check ((Get-Item "$k\.jpg\OpenWithProgids").GetValueNames() -contains 'Palantir.Image') 'jpg in "Apri con"'
Check ((Get-ItemProperty "$k\Palantir.Video\shell\open\command").'(default)' -like '*palantir.exe" "%1"') 'comando per i video'
Words 'Image' 'Universal *' 'inglese'
# Un aggiornamento con il programma aperto deve chiuderlo e sostituirlo.
$p = Setup it
Check ($p.ExitCode -eq 0) 'aggiornamento a programma aperto'
Words 'Immagine' 'Visualizzatore *' 'italiano'
Start-Sleep 4
$new = Get-Process palantir -ErrorAction SilentlyContinue
Check ($new -and $new.Id -ne $run.Id) 'nuova copia avviata'
$new | Stop-Process -Force
Start-Process "$app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES'
Start-Sleep 8
Check (-not (Test-Path "$app\palantir.exe")) 'disinstallazione'
Check (-not (Test-Path "$k\Palantir.Image")) 'registro ripulito'
