; Installer di Palantir (Inno Setup 6). Si installa solo per l'utente: niente diritti di amministratore.
#ifndef Version
  #define Version "0.0.0"
#endif

[Setup]
AppId={{6B0E3B5C-3F0B-4B7E-9C55-7A1E0F2B8D11}
AppName=Palantir
AppVersion={#Version}
AppVerName=Palantir {#Version}
AppPublisher=Palantir
AppPublisherURL=https://github.com/tommi-tr/my-palantir-player
DefaultDirName={localappdata}\Programs\Palantir
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\dist
OutputBaseFilename=Palantir-Setup
SetupIconFile=..\assets\palantir.ico
UninstallDisplayIcon={app}\palantir.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesAssociations=yes
CloseApplications=force
RestartApplications=no
; La lingua è quella di Windows; si chiede solo se non è fra queste.
ShowLanguageDialog=auto

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
en.About=Universal viewer for images, videos, audio and documents
it.About=Visualizzatore universale di immagini, video, audio e documenti
en.SetDefault=Choose Palantir as the default program
it.SetDefault=Scegli Palantir come programma predefinito
en.KindImage=Image
it.KindImage=Immagine
en.KindVideo=Video
it.KindVideo=Video
en.KindAudio=Audio
it.KindAudio=Audio
en.KindDocument=Document
it.KindDocument=Documento
en.KindText=Text
it.KindText=Testo

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "..\dist\app\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\Palantir"; Filename: "{app}\palantir.exe"
Name: "{autodesktop}\Palantir"; Filename: "{app}\palantir.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Palantir\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Palantir"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Palantir\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "{cm:About}"
Root: HKCU; Subkey: "Software\Palantir\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\palantir.exe,0"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Palantir"; ValueData: "Software\Palantir\Capabilities"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\palantir.exe"; ValueType: string; ValueData: "{app}\palantir.exe"; Flags: uninsdeletekey

[Run]
Filename: "ms-settings:defaultapps?registeredAppUser=Palantir"; Description: "{cm:SetDefault}"; Flags: postinstall skipifsilent shellexec nowait unchecked
Filename: "{app}\palantir.exe"; Description: "{cm:LaunchProgram,Palantir}"; Flags: postinstall skipifsilent nowait
Filename: "{app}\palantir.exe"; Flags: nowait; Check: Relaunch

[Code]
const
  Classes = 'Software\Classes\';
  Images = 'jpg jpeg jfif png apng gif bmp webp heic heif avif tif tiff svg psd tga hdr exr qoi dds jxr jxl raw cr2 cr3 nef nrw arw dng orf rw2 raf pef srw';
  Videos = 'mp4 m4v mov avi mkv webm wmv flv mpg mpeg mts m2ts 3gp ogv vob';
  Audios = 'mp3 wav flac m4a aac ogg opus wma aiff aif';
  Docs = 'pdf doc docx xls xlsx ppt pptx odt ods odp csv rtf';
  Texts = 'txt log md json xml';

function Relaunch: Boolean;
var
  i: Integer;
begin
  Result := False;
  for i := 1 to ParamCount do
    if CompareText(ParamStr(i), '/RELAUNCH') = 0 then
      Result := WizardSilent;
end;

procedure Group(Id, List: String; Add: Boolean);
var
  Title, Ext, Cmd: String;
  P: Integer;
begin
  Title := CustomMessage('Kind' + Id);
  Id := 'Palantir.' + Id;
  if Add then begin
    Cmd := '"' + ExpandConstant('{app}\palantir.exe') + '" "%1"';
    RegWriteStringValue(HKCU, Classes + Id, '', Title);
    RegWriteStringValue(HKCU, Classes + Id + '\DefaultIcon', '', ExpandConstant('{app}\palantir.exe,0'));
    RegWriteStringValue(HKCU, Classes + Id + '\shell\open\command', '', Cmd);
    RegWriteStringValue(HKCU, Classes + 'Applications\palantir.exe', 'FriendlyAppName', 'Palantir');
    RegWriteStringValue(HKCU, Classes + 'Applications\palantir.exe\shell\open\command', '', Cmd);
  end else
    RegDeleteKeyIncludingSubkeys(HKCU, Classes + Id);
  List := List + ' ';
  while Length(List) > 0 do begin
    P := Pos(' ', List);
    Ext := '.' + Copy(List, 1, P - 1);
    Delete(List, 1, P);
    if Add then begin
      RegWriteStringValue(HKCU, 'Software\Palantir\Capabilities\FileAssociations', Ext, Id);
      RegWriteStringValue(HKCU, Classes + Ext + '\OpenWithProgids', Id, '');
      RegWriteStringValue(HKCU, Classes + 'Applications\palantir.exe\SupportedTypes', Ext, '');
    end else
      RegDeleteValue(HKCU, Classes + Ext + '\OpenWithProgids', Id);
  end;
end;

procedure Associations(Add: Boolean);
begin
  Group('Image', Images, Add);
  Group('Video', Videos, Add);
  Group('Audio', Audios, Add);
  Group('Document', Docs, Add);
  Group('Text', Texts, Add);
  if not Add then
    RegDeleteKeyIncludingSubkeys(HKCU, Classes + 'Applications\palantir.exe');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Associations(True);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    Associations(False);
end;
