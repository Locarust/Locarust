; Locarust kurulum paketi (Inno Setup 6). Doğrudan değil, scripts\build-release.ps1 ile derlenir:
;   AppVersion, Stage (paketlenecek klasör), OutDir ve Root dışarıdan verilir.

#ifndef AppVersion
  #error AppVersion tanımlı değil; scripts\build-release.ps1 kullanın.
#endif

[Setup]
AppId={{8F3C2A51-6D4E-4B7A-9C1E-2F5A7B9D0E13}
AppName=Locarust
AppVersion={#AppVersion}
AppVerName=Locarust {#AppVersion}
AppPublisher=slaweally
AppPublisherURL=https://github.com/slaweally/Locarust
AppSupportURL=https://github.com/slaweally/Locarust/issues
AppUpdatesURL=https://github.com/slaweally/Locarust/releases
; nginx ve PostgreSQL Türkçe karakterli/boşluklu yollarda sorun çıkarır; kök dizinde sade bir yol.
DefaultDirName={sd}\Locarust
DisableProgramGroupPage=yes
; Yönetici yetkisi istemez: C:\ altında klasör açmaya standart kullanıcının da izni vardır.
; Böylece güncellemeler UAC onayı olmadan kurulabilir.
PrivilegesRequired=lowest
OutputDir={#OutDir}
OutputBaseFilename=Locarust-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
LZMAUseSeparateProcess=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#Root}\LICENSE
SetupIconFile={#Root}\icons\icon.ico
UninstallDisplayIcon={app}\locarust.exe
UninstallDisplayName=Locarust
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
SetupLogging=yes

[Languages]
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
; Yalnızca program ve servis sürümleri. www, data, etc, backups, logs kullanıcınındır:
; kurulum/güncelleme onlara dokunmaz, kaldırma da silmez.
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Locarust"; Filename: "{app}\locarust.exe"
Name: "{autodesktop}\Locarust"; Filename: "{app}\locarust.exe"; Tasks: desktopicon

[Run]
; Sessiz güncellemede de çalışır (skipifsilent yok): güncelleme bitince Locarust yeniden açılır.
Filename: "{app}\locarust.exe"; Description: "{cm:LaunchProgram,Locarust}"; Flags: nowait postinstall

[Code]
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Dir: String;
  I: Integer;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    Dir := WizardDirValue;
    for I := 1 to Length(Dir) do
      if (Ord(Dir[I]) > 127) or (Dir[I] = ' ') then
      begin
        MsgBox('Kurulum klasörünün yolunda Türkçe karakter veya boşluk olmamalı (örnek: C:\Locarust).' + #13#10 +
               'The install path must not contain spaces or non-ASCII characters.', mbError, MB_OK);
        Result := False;
        Exit;
      end;
  end;
end;
