; Windows installer. Built by .github/workflows/release.yml:
;   iscc /DAppVersion=1.2.0 /DStageDir=<folder with trinect.exe> /O<out> trinect.iss

#ifndef AppVersion
  #error Pass /DAppVersion=<version>
#endif
#ifndef StageDir
  #error Pass /DStageDir=<folder with trinect.exe, README.md, the licenses and the notices>
#endif

[Setup]
; Keeps upgrades and the uninstall entry together: never change it.
AppId={{62CF7B67-3262-48D0-B70F-AC1EB9B84B02}
AppName=Trinect
AppVersion={#AppVersion}
AppPublisher=Lucas Motta
AppPublisherURL=https://github.com/lucaswotta/trinect
DefaultDirName={autopf}\Trinect
DefaultGroupName=Trinect
DisableProgramGroupPage=yes
; Installs for the current user without asking for administrator rights;
; the dialog still offers installing for everyone.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=trinect-{#AppVersion}-windows-x86_64-setup
SetupIconFile=..\..\crates\trinect\assets\icon\io.github.lucaswotta.Trinect.ico
UninstallDisplayIcon={app}\trinect.exe
LicenseFile={#StageDir}\LICENSE-MIT
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\trinect.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD-PARTY-LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\OFL-Inter.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\OFL-JetBrainsMono.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Trinect"; Filename: "{app}\trinect.exe"
Name: "{autodesktop}\Trinect"; Filename: "{app}\trinect.exe"; Tasks: desktopicon

[Registry]
; trinect:// links (docs/como-usar.md). HKA is the current user's
; classes in a per-user install, the machine's when installed for
; everyone; the uninstall removes the key.
Root: HKA; Subkey: "Software\Classes\trinect"; ValueType: string; ValueName: ""; ValueData: "URL:Trinect"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\trinect"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\trinect\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\trinect.exe"",0"
Root: HKA; Subkey: "Software\Classes\trinect\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\trinect.exe"" --open-link ""%1"""

[Run]
Filename: "{app}\trinect.exe"; Description: "{cm:LaunchProgram,Trinect}"; Flags: nowait postinstall skipifsilent
