# Avvia il programma vero su Windows, apre ogni formato, fotografa la finestra e controlla l'esito.
$ErrorActionPreference = 'Continue'
$root = (Get-Location).Path
$out = "$root\smoke"; $m = "$out\media"
New-Item -ItemType Directory -Force $m | Out-Null
# Preparativi in parallelo: codec di Windows, ffmpeg e librerie per creare i campioni.
$t0 = Get-Date
$mf = Start-ThreadJob { Install-WindowsFeature Server-Media-Foundation | Out-Null }
$ff = Start-ThreadJob { if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) { choco install ffmpeg-shared -y --no-progress | Out-Null } }
$py = Start-ThreadJob { python -m pip install --quiet pillow pillow-heif python-docx python-pptx openpyxl reportlab 2>&1 | Out-Null }
foreach ($j in $mf, $ff, $py) { $j | Receive-Job -Wait; Write-Host "pronto dopo $([int]((Get-Date) - $t0).TotalSeconds) s" }
$env:Path += ';C:\ProgramData\chocolatey\bin'
python tools/make_samples.py $m 2>&1 | Select-String -NotMatch 'x265'
Write-Host "campioni dopo $([int]((Get-Date) - $t0).TotalSeconds) s"
$env:APPDATA = "$out\appdata"
$exe = "$root\target\debug\palantir.exe"
function Run($name, $file, $lines, $secs = 170) {
  $s = "$out\$name.txt"; Set-Content $s $lines -Encoding utf8NoBOM
  $env:PALANTIR_SCRIPT = $s
  $p = Start-Process $exe -ArgumentList "`"$file`"" -PassThru
  if (-not $p.WaitForExit($secs * 1000)) { Write-Host "::error::$name non è terminato"; $p.Kill(); $script:male = 1 }
  if ($p.ExitCode) { $script:male = 1 }
  Write-Host "== $name (uscita $($p.ExitCode))"; Get-Content "$s.log"
  # Le righe "atteso" e "non" degli script controllano lo stato del programma.
  $bad = @(Get-Content "$s.log" | Select-String '^\[\d+\] ERRORE ')
  if ($bad) { Write-Host "::error::$name`: $($bad.Count) controlli non superati"; $script:male = 1 }
  $done = (Get-Content $s -Encoding utf8 | Select-String '^(atteso|non) ').Count
  $seen = @(Get-Content "$s.log" | Select-String '^\[\d+\] (ok|ERRORE) (atteso|non) ').Count
  if ($done -ne $seen) { Write-Host "::error::$name`: eseguiti $seen controlli su $done"; $script:male = 1 }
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
$ui = (Get-Content tools/interfaccia.txt) -replace '@', "$out\"
Run interfaccia $files[0].FullName $ui 90
# Lingue, percorso, cestino, rotazioni salvate e "Apri con".
Get-Process OpenWith, mspaint, firefox -ErrorAction SilentlyContinue | Stop-Process -Force
Run novita $files[0].FullName ((Get-Content tools/novita.txt -Encoding utf8) -replace '@', "$out\") 300
Get-Process OpenWith, mspaint, firefox -ErrorAction SilentlyContinue | Format-Table Name, MainWindowTitle -AutoSize | Out-String | Write-Host
if (Get-Process OpenWith -ErrorAction SilentlyContinue) { Write-Host '::error::"Apri con" ha aperto anche la finestra di Windows'; $male = 1 }
if (-not (Get-Process mspaint -ErrorAction SilentlyContinue)) { Write-Host '::error::"Apri con" non ha avviato Paint'; $male = 1 }
python -c "from PIL import ImageGrab; ImageGrab.grab().save(r'$out\w12-apricon-schermo.png')"
Get-Process OpenWith, mspaint, firefox -ErrorAction SilentlyContinue | Stop-Process -Force
python -c "from PIL import Image; o = Image.open(r'$m\02 ruotata.jpeg').getexif().get(274); print('orientamento salvato chiudendo:', o); raise SystemExit(o != 3)"
if ($LASTEXITCODE) { Write-Host '::error::rotazione persa chiudendo subito'; $male = 1 }
# Invio chiude il programma, anche a schermo intero; mentre si rinomina conferma e basta.
Copy-Item "$m\01 foto grande.jpg" "$m\zz invio.jpg"
Run invio "$m\zz invio.jpg" @(
  'ready', 'ripetuto', 'rilascia', 'wait 500', 'atteso zz invio.jpg',
  'key 71', 'wait 400', 'scrivi zz rinominata', 'rilascia', 'fatto', 'wait 500', 'atteso zz rinominata.jpg',
  'key 7a', 'wait 500', 'invio') 60
# "Apri con" un'app dello Store: deve ricevere il file, non aprirsi vuota.
try {
  & "$root\tools\prova-store.ps1" $out
  $avuto = "$env:PUBLIC\prova-store.txt"
  Remove-Item $avuto -ErrorAction SilentlyContinue
  Run store "$m\02 ruotata.jpeg" @('ready', 'wait 2500', 'log programmi', 'apricon provastore', 'wait 5000', 'quit') 60
  $testo = "$(Get-Content $avuto -Raw -Encoding utf8 -ErrorAction SilentlyContinue)"
  Write-Host "l'app dello Store ha ricevuto: $testo"
  if (-not $testo.Contains('02 ruotata.jpeg')) { Write-Host '::error::"Apri con" non ha consegnato il file all''app dello Store'; $male = 1 }
  # Deve essere passato dalla via del doppio clic, quella che serve a Foto.
  if (-not (Select-String -Path "$out\store.txt.log" -SimpleMatch 'classe Some(')) { Write-Host '::error::tipo dell''app dello Store non trovato nel registro'; $male = 1 }
} catch { Write-Host "::error::prova dell'app dello Store: $_"; $male = 1 }
finally { powershell -NoProfile -Command 'Get-AppxPackage Palantir.ProvaStore | Remove-AppxPackage' }
# Un video ruotato mentre va, chiudendo subito: la rotazione deve restare nel file.
Run chiusura "$m\20 filmato #1.mp4" @('ready', 'key 20', 'wait 700', 'key 52', 'quit') 60
$r = "$(ffprobe -v error -select_streams v:0 -show_entries stream_side_data=rotation -of csv=p=0 "$m\20 filmato #1.mp4")".Trim(',', ' ')
Write-Host "orientamento del video salvato chiudendo: $r"
if ($r -ne '-90') { Write-Host '::error::rotazione del video persa chiudendo subito'; $male = 1 }
# Le anteprime di Windows vivono in una finestra a parte: si fotografa lo schermo.
Remove-Item Env:PALANTIR_SCRIPT
$p = Start-Process $exe -ArgumentList "`"$m\47 ricco.rtf`"" -PassThru
Start-Sleep 5
python -c "from PIL import ImageGrab; ImageGrab.grab().save(r'$out\z-rtf.png')"
$p.Kill()
# Aggiornamento vero: fingendosi una versione vecchia, scarica da GitHub l'ultima pubblicata e la installa.
$env:PALANTIR_FINGI = '0.0.1'
Run aggiornamento $files[0].FullName @('aggiorna', 'quit') 100
if (Get-Content "$out\aggiornamento.txt.log" | Select-String 'Latest') { Write-Host 'nessuna versione pubblicata: salto' }
else {
  $app = "$env:LOCALAPPDATA\Programs\Palantir\palantir.exe"
  $ok = $false
  foreach ($i in 1..40) { Start-Sleep 1; $ok = Get-Process palantir -ErrorAction SilentlyContinue | Where-Object Path -eq $app; if ($ok) { break } }
  if ($ok) { Write-Host "aggiornamento riuscito dopo $i s: $((Get-Item $app).Length) byte"; $ok | Stop-Process -Force } else { Write-Host '::error::aggiornamento non riuscito'; $script:male = 1 }
}
Remove-Item -Recurse -Force $m, "$out\appdata"
python tools/provini.py $out
if ($script:male) { exit 1 }
