# Avvia il programma vero su Windows, apre ogni formato, fotografa la finestra e controlla l'esito.
$ErrorActionPreference = 'Continue'
$root = (Get-Location).Path
$out = "$root\smoke"; $m = "$out\media"
New-Item -ItemType Directory -Force $m | Out-Null
try { Install-WindowsFeature Server-Media-Foundation | Out-Null } catch { Write-Host "MF: $_" }
if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { choco install ffmpeg-shared -y --no-progress | Out-Null; $env:Path += ";C:\ProgramData\chocolatey\bin" }
python -m pip install --quiet pillow pillow-heif python-docx python-pptx openpyxl reportlab 2>&1 | Out-Null
python tools/make_samples.py $m 2>&1 | Select-String -NotMatch 'x265'
$env:APPDATA = "$out\appdata"
$exe = "$root\target\debug\palantir.exe"
function Run($name, $file, $lines, $secs = 170) {
  $s = "$out\$name.txt"; Set-Content $s $lines -Encoding utf8NoBOM
  $env:PALANTIR_SCRIPT = $s
  $p = Start-Process $exe -ArgumentList "`"$file`"" -PassThru
  if (-not $p.WaitForExit($secs * 1000)) { Write-Host "::error::$name non è terminato"; $p.Kill() }
  Write-Host "== $name (uscita $($p.ExitCode))"; Get-Content "$s.log"
}
$files = Get-ChildItem $m -File | Sort-Object Name
$lines = @('size 1280 800')
foreach ($f in $files) {
  $n = $f.Name.Substring(0, 2)
  $lines += "open $($f.FullName)", 'mark', 'ready', 'log', 'wait 350', "shot $out\$n.png"
  if ($f.Extension -in '.mp4', '.mov', '.webm', '.flv', '.mkv', '.mp3', '.wav', '.flac') { $lines += 'key 20', 'wait 1500', 'log dopo il play', "shot $out\$n-play.png" }
}
$lines += 'quit'
Run formati $files[0].FullName $lines
Remove-Item -Recurse -Force $m\*.x -ErrorAction SilentlyContinue
