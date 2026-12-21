; VibeClicker per-user installer (Inno Setup 6).
;
; Build:  ISCC.exe /DAppVersion=0.1.5 /DSourceExe=..\dist\VibeClicker.exe installer\vibeclicker.iss
;
; Installs to %LOCALAPPDATA%\Programs\VibeClicker without admin rights, so the
; app can update itself. Settings and recordings in %APPDATA%\VibeClicker are
; kept on uninstall.
;
; The app's auto-updater runs this installer with /VERYSILENT; in that mode the
; app is closed during the update and started again afterwards.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\vibeclicker.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
; Never change AppId: Windows uses it to recognise upgrades of the same app.
AppId={{15C7A33A-4E65-4216-9E87-2D34FF9BEFFC}
AppName=VibeClicker
AppVersion={#AppVersion}
AppVerName=VibeClicker {#AppVersion}
AppPublisher=dobriux
AppPublisherURL=https://github.com/dobriux/VibeClicker
AppSupportURL=https://github.com/dobriux/VibeClicker/issues
AppUpdatesURL=https://github.com/dobriux/VibeClicker/releases
VersionInfoVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\VibeClicker
DefaultGroupName=VibeClicker
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=VibeClicker-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\VibeClicker.exe
UninstallDisplayName=VibeClicker
CloseApplications=force
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "VibeClicker.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\VibeClicker"; Filename: "{app}\VibeClicker.exe"
Name: "{autodesktop}\VibeClicker"; Filename: "{app}\VibeClicker.exe"; Tasks: desktopicon

[Registry]
; The app adds this value itself when "Start with Windows" is on; remove it on uninstall.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "VibeClicker"; Flags: uninsdeletevalue

[Run]
; Normal install: offer to launch at the end.
Filename: "{app}\VibeClicker.exe"; Description: "{cm:LaunchProgram,VibeClicker}"; Flags: nowait postinstall skipifsilent
; Silent install (auto-update): start the updated app again.
Filename: "{app}\VibeClicker.exe"; Flags: nowait; Check: WizardSilent
