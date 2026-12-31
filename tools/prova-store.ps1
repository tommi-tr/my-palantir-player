# Un'app dello Store finta, che scrive il file ricevuto. Serve a provare "Apri con" dove Foto non c'è.
# Dichiara due volte lo stesso formato, come capita a Foto: l'attivazione diretta allora fallisce.
param($dir)
$ErrorActionPreference = 'Stop'
$pkg = "$dir\store"
New-Item -ItemType Directory -Force $pkg | Out-Null
reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock /v AllowDevelopmentWithoutDevLicense /t REG_DWORD /d 1 /f | Out-Null
Set-Content "$pkg\prova.cs" @'
class P { static void Main(string[] a) {
  System.IO.File.AppendAllText(System.Environment.GetEnvironmentVariable("PUBLIC") + @"\prova-store.txt", "[" + string.Join("|", a) + "]\r\n");
} }
'@
& "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /target:winexe "/out:$pkg\ProvaStore.exe" "$pkg\prova.cs"
if ($LASTEXITCODE) { throw 'csc' }
Copy-Item assets/palantir.png "$pkg\logo.png"
Set-Content "$pkg\AppxManifest.xml" @'
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
  xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
  xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
  IgnorableNamespaces="uap rescap">
  <Identity Name="Palantir.ProvaStore" Publisher="CN=Prova" Version="1.0.0.0" ProcessorArchitecture="x64" />
  <Properties><DisplayName>ProvaStore Paint</DisplayName><PublisherDisplayName>Prova</PublisherDisplayName><Logo>logo.png</Logo></Properties>
  <Resources><Resource Language="en-us" /></Resources>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" /></Dependencies>
  <Capabilities><rescap:Capability Name="runFullTrust" /></Capabilities>
  <Applications>
    <Application Id="App" Executable="ProvaStore.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="ProvaStore Paint" Description="Prova" BackgroundColor="transparent" Square150x150Logo="logo.png" Square44x44Logo="logo.png" />
      <Extensions>
        <uap:Extension Category="windows.fileTypeAssociation">
          <uap:FileTypeAssociation Name="provauno"><uap:SupportedFileTypes><uap:FileType>.jpeg</uap:FileType></uap:SupportedFileTypes></uap:FileTypeAssociation>
        </uap:Extension>
        <uap:Extension Category="windows.fileTypeAssociation">
          <uap:FileTypeAssociation Name="provadue"><uap:SupportedFileTypes><uap:FileType>.jpeg</uap:FileType></uap:SupportedFileTypes></uap:FileTypeAssociation>
        </uap:Extension>
      </Extensions>
    </Application>
  </Applications>
</Package>
'@
powershell -NoProfile -Command "Add-AppxPackage -Register '$pkg\AppxManifest.xml'"
if ($LASTEXITCODE) { throw 'Add-AppxPackage' }
