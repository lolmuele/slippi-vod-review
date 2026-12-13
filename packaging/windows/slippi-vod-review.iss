; Inno Setup script for the Windows installer (plan step 8.1).
;
;   iscc /DAppVersion=0.1.0 /DStage=<folder with the files below> /DOutDir=<output folder> packaging\windows\slippi-vod-review.iss
;
; Stage must contain: slippi-vod-review.exe, libmpv-2.dll, ffmpeg.exe, ffmpeg-LICENSE.txt.
; The icon, LICENSE and THIRD-PARTY.md are taken from the repository.
; Installs per user by default (no administrator prompt); the user can choose all users instead.

#ifndef AppVersion
  #error Pass /DAppVersion=<version>
#endif
#ifndef Stage
  #error Pass /DStage=<folder with the built files>
#endif
#ifndef OutDir
  #define OutDir "."
#endif

#define AppName "Slippi VOD Review"
#define ExeName "slippi-vod-review.exe"
#define Repo AddBackslash(SourcePath) + "..\.."

[Setup]
; Never change AppId: Windows uses it to find the installed app for upgrades and uninstalls.
AppId={{6B1E3C59-2B7E-4C35-9C3A-5F0D8B0E7A41}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=slippi-vod-review
AppPublisherURL=https://github.com/lolmuele/slippi-vod-review
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutDir}
OutputBaseFilename=slippi-vod-review-{#AppVersion}-windows-x64-setup
SetupIconFile={#Repo}\packaging\icons\slippi-vod-review.ico
UninstallDisplayIcon={app}\slippi-vod-review.ico
UninstallDisplayName={#AppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Stage}\{#ExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
; HQ renders (6.2) look for ffmpeg next to the exe first.
Source: "{#Stage}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\ffmpeg-LICENSE.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#Repo}\LICENSE"; DestDir: "{app}\licenses"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Repo}\packaging\THIRD-PARTY.md"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#Repo}\packaging\icons\slippi-vod-review.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#ExeName}"; IconFilename: "{app}\slippi-vod-review.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#ExeName}"; IconFilename: "{app}\slippi-vod-review.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\{#ExeName}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
