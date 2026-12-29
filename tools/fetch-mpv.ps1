# Mette libmpv (compilazione LGPL) nella cartella indicata, presa dall'installer della nostra versione 1.1.0.
# Chi compila libmpv sostituisce i suoi file sotto lo stesso indirizzo: da lì l'impronta non torna più.
# Per aggiornare libmpv: scaricare la compilazione nuova, controllarne l'impronta, e cambiare queste righe.
param([Parameter(Mandatory)][string]$Dest)
$ErrorActionPreference = 'Stop'
$url = 'https://github.com/tommi-tr/my-palantir-player/releases/download/v1.1.0/Palantir-Setup.exe'
$sha = 'e0ad4d1b7fcdce0e7c43d4c66ff15ea2b09e890539a45c64db34b0ea6f4997db'
New-Item -ItemType Directory -Force $Dest | Out-Null
$tmp = Join-Path ([IO.Path]::GetTempPath()) 'palantir-mpv'
New-Item -ItemType Directory -Force $tmp | Out-Null
Invoke-WebRequest $url -OutFile "$tmp\setup.exe"
if ((Get-FileHash "$tmp\setup.exe" -Algorithm SHA256).Hash -ne $sha) { throw 'libmpv: impronta diversa da quella attesa' }
# Si installa in una cartella provvisoria, si prende la libreria e si disinstalla.
$p = Start-Process "$tmp\setup.exe" "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOICONS /TASKS="""" /DIR=""$tmp\app""" -PassThru
if (-not $p.WaitForExit(90000)) { throw "libmpv: l'installer non termina" }
if (-not (Test-Path "$tmp\app\libmpv-2.dll")) { throw 'libmpv-2.dll non trovata' }
Copy-Item "$tmp\app\libmpv-2.dll" $Dest -Force
Start-Process "$tmp\app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES'
foreach ($i in 1..60) { if (-not (Test-Path "$tmp\app\unins000.exe")) { break }; Start-Sleep -Milliseconds 500 }
Write-Host "libmpv: $((Get-Item "$Dest\libmpv-2.dll").Length) byte, $((Get-FileHash "$Dest\libmpv-2.dll" -Algorithm SHA256).Hash)"
