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
# Il testo che Esplora file mette nella colonna "Tipo".
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class Tipo {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Info { public IntPtr icon; public int index; public uint attr;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string name; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)] public string type; }
  [DllImport("shell32", CharSet = CharSet.Unicode)] static extern IntPtr SHGetFileInfoW(string p, uint a, ref Info i, int n, uint f);
  [DllImport("shell32")] static extern void SHChangeNotify(int e, uint f, IntPtr a, IntPtr b);
  public static string Di(string p) { SHChangeNotify(0x08000000, 0x1000, IntPtr.Zero, IntPtr.Zero); var i = new Info(); SHGetFileInfoW(p, 0x80, ref i, Marshal.SizeOf(i), 0x410); return i.type; }
}
'@
$k = 'HKCU:\Software\Classes'
# Estensioni inventate, associate a Palantir come se l'utente l'avesse scelto come predefinito.
$fake = @{ pala = 'Image'; palb = 'Video'; palc = 'Audio'; pald = 'Document'; pale = 'Text' }
foreach ($e in $fake.Keys) { New-Item "$k\.$e" -Value "Palantir.$($fake[$e])" -Force | Out-Null }
# Come dopo una versione vecchia, che chiamava "Immagine" ogni foto.
New-Item "$k\Palantir.Image" -Value 'Immagine' -Force | Out-Null
Check ([Tipo]::Di('foto.pala') -eq 'Immagine') 'la prova riconosce il vecchio nome generico'
function Words($about, $what) {
  foreach ($e in $fake.Keys) { $t = [Tipo]::Di("prova.$e"); Check ($t -match "\b$e\b") "tipo di file con il formato in $what ($t)" }
  Check ((Get-ItemProperty 'HKCU:\Software\Palantir\Capabilities').ApplicationDescription -like $about) "descrizione in $what"
}
$p = Setup en
Check ($p.ExitCode -eq 0) 'installazione silenziosa'
Check (Test-Path "$app\palantir.exe") 'palantir.exe'
Check (Test-Path "$app\libmpv-2.dll") 'libmpv-2.dll'
Start-Sleep 4
$run = Get-Process palantir -ErrorAction SilentlyContinue
Check $run 'riavvio dopo un aggiornamento'
Check ((Get-Item "$k\.jpg\OpenWithProgids").GetValueNames() -contains 'Palantir.Image') 'jpg in "Apri con"'
Check ((Get-ItemProperty "$k\Palantir.Video\shell\open\command").'(default)' -like '*palantir.exe" "%1"') 'comando per i video'
Words 'Universal *' 'inglese'
# Un aggiornamento con il programma aperto deve chiuderlo e sostituirlo.
$p = Setup it
Check ($p.ExitCode -eq 0) 'aggiornamento a programma aperto'
Words 'Visualizzatore *' 'italiano'
Start-Sleep 4
$new = Get-Process palantir -ErrorAction SilentlyContinue
Check ($new -and $new.Id -ne $run.Id) 'nuova copia avviata'
$new | Stop-Process -Force
Start-Process "$app\unins000.exe" '/VERYSILENT /SUPPRESSMSGBOXES'
Start-Sleep 8
Check (-not (Test-Path "$app\palantir.exe")) 'disinstallazione'
Check (-not (Test-Path "$k\Palantir.Image")) 'registro ripulito'
foreach ($e in $fake.Keys) { Remove-Item "$k\.$e" -Recurse }
