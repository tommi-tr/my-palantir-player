# Scarica libmpv (compilazione LGPL) nella cartella indicata. Versione e impronta sono fissate:
# per aggiornarla si cambiano queste due righe (l'impronta è nella pagina della release).
param([Parameter(Mandatory)][string]$Dest)
$ErrorActionPreference = 'Stop'
$url = 'https://github.com/zhongfly/mpv-winbuild/releases/download/2026-12-29-79b6025643/mpv-dev-lgpl-x86_64-20261229-git-79b6025643.7z'
$sha = '15891b4bc611b532cee30227e0eab6ee6889c4375b02fb0b1274fa34fddd939b'
New-Item -ItemType Directory -Force $Dest | Out-Null
$z = Join-Path ([IO.Path]::GetTempPath()) 'mpv-dev.7z'
Invoke-WebRequest $url -OutFile $z
if ((Get-FileHash $z -Algorithm SHA256).Hash -ne $sha) { throw 'libmpv: impronta diversa da quella attesa' }
& 7z e $z "-o$Dest" libmpv-2.dll -y | Out-Null
if (-not (Test-Path "$Dest/libmpv-2.dll")) { throw 'libmpv-2.dll non trovata' }
