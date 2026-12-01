; Locarust installer (Inno Setup 6). Built through scripts\build-release.ps1, not directly:
;   AppVersion, Stage (the folder to package), OutDir and Root come from outside.

#ifndef AppVersion
  #error AppVersion is not defined; use scripts\build-release.ps1.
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
; nginx and PostgreSQL break on paths with spaces or non-ASCII characters; a plain path at the root.
DefaultDirName={sd}\Locarust
DisableProgramGroupPage=yes
; No admin rights: a standard user may create folders under C:\ too,
; so updates install without a UAC prompt.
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
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"

[CustomMessages]
en.BadPath=The install path must not contain spaces or non-English characters (example: C:\Locarust).
tr.BadPath=Kurulum klasörünün yolunda boşluk veya Türkçe karakter olmamalı (örnek: C:\Locarust).

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
; Only the program and service versions. www, data, etc, backups and logs belong to the user:
; installs and updates never touch them and uninstalling never deletes them.
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Locarust"; Filename: "{app}\locarust.exe"
Name: "{autodesktop}\Locarust"; Filename: "{app}\locarust.exe"; Tasks: desktopicon

[Run]
; Runs during silent updates too (no skipifsilent): Locarust reopens when the update finishes.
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
        MsgBox(ExpandConstant('{cm:BadPath}'), mbError, MB_OK);
        Result := False;
        Exit;
      end;
  end;
end;
