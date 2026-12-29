# Apre con il programma vero un campione di ogni formato che l'installer dichiara a Windows, e controlla che si veda davvero.
# Un formato dichiarato senza campione, o che non si apre, fa fallire la prova. I campioni si creano con make_campioni.py.
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$out = "$root\formati"; $m = "$out\media"
New-Item -ItemType Directory -Force $m | Out-Null
Copy-Item tools/campioni/* $m
Install-WindowsFeature Server-Media-Foundation | Out-Null
$env:APPDATA = "$out\appdata"
$lists = @{}
Select-String -Path installer/palantir.iss -Pattern "^  (Images|Videos|Audios|Docs|Texts) = '(.+)';" | ForEach-Object { $lists[$_.Matches[0].Groups[1].Value] = $_.Matches[0].Groups[2].Value -split ' ' }
if ($lists.Count -ne 5) { throw "Elenchi dei formati non trovati nell'installer" }
$lines = @('size 1000 700')
foreach ($k in 'Images', 'Videos', 'Audios', 'Docs', 'Texts') {
  foreach ($e in $lists[$k]) {
    $f = "$m\prova.$e"
    if (-not (Test-Path $f)) { throw "Manca il campione per .$e" }
    $lines += "open $f", 'ready'
    # Il primo SVG con scritte legge tutti i caratteri di Windows: su una macchina di prova lenta 20 secondi non bastano.
    if ($e -eq 'svg') { $lines += 'ready', 'ready' }
    $lines += switch ($k) {
      'Images' { 'non ERRORE'; if ($e -eq 'jxr') { 'atteso di 256x256 ' } elseif ($e -in (-split 'raw cr2 cr3 nef nrw arw dng orf rw2 raf pef srw')) { 'atteso di 1200x800 ' } else { 'atteso di 320x200 ' } }
      'Videos' { 'atteso err=None'; 'atteso dims=Ready(Some((352, 288)))'; 'atteso suono=true' }
      'Audios' { 'atteso err=None'; 'atteso dims=Ready(None)'; 'atteso suono=true' }
      'Docs' { 'non ERRORE'; if ($e -eq 'pdf') { 'atteso | img ' } else { 'atteso | doc ' } }
      'Texts' { 'non ERRORE'; 'atteso | testo ' }
    }
    if ($k -in 'Videos', 'Audios') { $lines += 'key 20', 'wait 900', 'non pos 0.00/' } else { $lines += 'wait 200' }
    $lines += "shot $out\$k-$e.png"
  }
}
$lines += 'quit'
$s = "$out\formati.txt"
Set-Content $s $lines -Encoding utf8NoBOM
$env:PALANTIR_SCRIPT = $s
$p = Start-Process "$root\target\debug\palantir.exe" -ArgumentList "`"$m\prova.jpg`"" -PassThru
$null = $p.Handle
$ended = $p.WaitForExit(240000)
if (-not $ended) { $p.Kill() }
$log = Get-Content "$s.log"
$bad = @($log | Select-String '^\[\d+\] ERRORE ')
$bad | ForEach-Object { Write-Host "::error::$_" }
$want = @($lines | Select-String '^(atteso|non) ').Count
$seen = @($log | Select-String '^\[\d+\] (ok|ERRORE) (atteso|non) ').Count
$log | Select-String 'suono=|ERRORE' | ForEach-Object { ($_ -split ' \| vedi')[0] }
Remove-Item -Recurse -Force $m, "$out\appdata"
Write-Host "Formati dichiarati: $(($lists.Values | ForEach-Object { $_ }).Count). Controlli: $seen su $want, non superati: $($bad.Count)."
if (-not $ended -or $p.ExitCode -or $bad -or $seen -ne $want) { Write-Host '::error::Non tutti i formati dichiarati si aprono'; exit 1 }
