; Instalador do Windows (Inno Setup 6). O workflow passa a versão: ISCC /DVersao=0.2.0 windows\phalanx.iss
[Setup]
AppId=io.github.TeamStardustBR.Phalanx
AppName=Phalanx
AppVersion={#Versao}
AppPublisher=Team Stardust
; instala só para o usuário, sem administrador: assim o atualizador roda sem perguntar nada
PrivilegesRequired=lowest
; quem reabre é a seção [Run]: sem isto poderiam abrir dois launchers
RestartApplications=no
DefaultDirName={autopf}\Phalanx
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\phalanx-launcher.exe
SetupIconFile=icon.ico
OutputDir=..\dist
OutputBaseFilename=phalanx-v{#Versao}-windows-x86_64-setup

[Languages]
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "..\target\release\phalanx-launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\assets\AdwaitaSans-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Phalanx"; Filename: "{app}\phalanx-launcher.exe"
Name: "{autodesktop}\Phalanx"; Filename: "{app}\phalanx-launcher.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\phalanx-launcher.exe"; Description: "{cm:LaunchProgram,Phalanx}"; Flags: nowait postinstall skipifsilent
; atualização silenciosa: reabre sozinho
Filename: "{app}\phalanx-launcher.exe"; Flags: nowait; Check: WizardSilent
