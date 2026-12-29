# Scarica libmpv (compilazione LGPL) nella cartella indicata.
param([Parameter(Mandatory)][string]$Dest)
$ErrorActionPreference = 'Stop'
$repo = 'zhongfly/mpv-winbuild'
New-Item -ItemType Directory -Force $Dest | Out-Null
$h = @{ 'User-Agent' = 'palantir-build' }
$rel = Invoke-RestMethod "https://api.github.com/repos/$repo/releases/latest" -Headers $h
$a = $rel.assets | Where-Object { $_.name -match '^mpv-dev-lgpl-x86_64-\d' } | Select-Object -First 1
Write-Host "mpv: $($rel.tag_name) $($a.name) $($a.size) $($a.digest)"
$z = Join-Path ([IO.Path]::GetTempPath()) $a.name
Invoke-WebRequest $a.browser_download_url -OutFile $z -Headers $h
& 7z e $z "-o$Dest" libmpv-2.dll -y | Out-Null
if (-not (Test-Path "$Dest/libmpv-2.dll")) { throw 'libmpv-2.dll non trovata' }
