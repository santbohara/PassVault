; PassVault installer for Windows, built with Inno Setup 6 by the release workflow:
;
;   set PV_VERSION=0.1.1
;   set PV_FILES=<folder holding passvault.exe, pvault.exe, LICENSE and README.md>
;   iscc packaging\windows\passvault.iss
;
; It installs for the current user by default (no administrator rights needed) and can install for
; everyone if the person running it chooses so. The uninstaller removes the program and its shortcuts and
; the start-at-sign-in entry. It never touches your vaults or your settings.

#define AppName "PassVault"
#define AppVersion GetEnv("PV_VERSION")
#define Files GetEnv("PV_FILES")
#if AppVersion == ""
  #error Set PV_VERSION (for example 0.1.1) before running iscc.
#endif
#if Files == ""
  #error Set PV_FILES to the folder that holds the built programs.
#endif

[Setup]
; Never change this value: Windows uses it to recognise an earlier install and upgrade it in place.
AppId={{7E65B6A2-34C6-4322-90E6-D7B7D98D44C5}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=PassVault
AppPublisherURL=https://github.com/santbohara/PassVault
AppSupportURL=https://github.com/santbohara/PassVault/issues
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=output
OutputBaseFilename=PassVault-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
LicenseFile={#Files}\LICENSE
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\passvault.exe
; The icon of the setup program itself. The installed programs carry their own, embedded at build time.
SetupIconFile=passvault.ico
; Offer to close a running PassVault instead of failing on a locked file.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start {#AppName} when I &sign in to Windows"; Flags: unchecked

[Files]
Source: "{#Files}\passvault.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Files}\pvault.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Files}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Files}\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\passvault.exe"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\passvault.exe"; Tasks: desktopicon

[Registry]
; The same per-user entry the program writes itself (Settings > Window and tray), so the two never disagree.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\passvault.exe"""; Tasks: startup; Flags: uninsdeletevalue

[Run]
Filename: "{app}\passvault.exe"; Description: "Start {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
// A PassVault kept in the tray ("Close to tray", "Start minimised") does not obey the installer's polite
// request to close, so Windows could not replace or remove passvault.exe while it ran. Stop it first.
// This is safe: the vault is saved after every change, so nothing is waiting to be written.
procedure StopRunningCopy();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM passvault.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningCopy();
  Result := '';
end;

// The program can switch "start when I sign in" on by itself, which the installer did not record, so the
// uninstaller removes that entry too; otherwise Windows would keep trying to start a program that is gone.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopRunningCopy();
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', '{#AppName}');
end;
