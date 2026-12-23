; TrayPaws Windows 설치 파일 (Inno Setup 6)
;   iscc /DAppVersion=0.2.0 /DSourceExe=..\target\release\traypaws.exe installer\traypaws.iss
;
; - 관리자 권한 없이 사용자 폴더(%LOCALAPPDATA%\Programs\TrayPaws)에 설치
; - 시작 메뉴 바로가기에 AppUserModelID 를 붙여 토스트 알림이 "TrayPaws" 로 보이게 한다
; - "Windows 시작 시 자동 실행" 선택 (앱 메뉴의 같은 설정과 같은 레지스트리 값)
; - 설치 · 제거 전에 실행 중인 TrayPaws 를 끝낸다

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\traypaws.exe"
#endif

#define AppName "TrayPaws"
#define AppExe "traypaws.exe"
; src/notify/windows.rs 의 APP_ID 와 같아야 한다
#define AppUserModelID "TrayPaws"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define RunValue "TrayPaws"
; 0.3.x 까지의 이름(RunCat): 설치되어 있으면 제거하고 새로 설치한다
#define OldUninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\{8F4E2B1C-6A3D-4C7E-9B5A-2D1F0E8C7A63}_is1"
#define OldRunValue "RunCat-Rust"

[Setup]
AppId={{162EAF94-B28B-4FEB-A663-01621F970A1C}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=veroroot
AppPublisherURL=https://github.com/veroroot/runcat_rust
AppSupportURL=https://github.com/veroroot/runcat_rust/issues
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=TrayPaws-Setup-{#AppVersion}
SetupIconFile=..\assets\AppIcon.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Languages]
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
korean.AutoStart=Windows 시작 시 자동 실행
english.AutoStart=Launch at Windows startup
korean.LaunchNow=TrayPaws 실행
english.LaunchNow=Launch TrayPaws

[Tasks]
Name: "autostart"; Description: "{cm:AutoStart}"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelID}"

[Registry]
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "StopTrayPaws"

[Code]
procedure StopApp(Exe: String);
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM ' + Exe, '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

// 설치된 0.3.x(RunCat)의 제거 프로그램. 없으면 빈 문자열.
function OldUninstaller(): String;
begin
  if RegQueryStringValue(HKCU, '{#OldUninstallKey}', 'UninstallString', Result) then
    Result := RemoveQuotes(Result)
  else
    Result := '';
end;

var
  AutoStartCarried: Boolean;

procedure CurPageChanged(CurPageID: Integer);
begin
  // 0.3.x 에서 자동 실행을 꺼 두었으면 꺼진 채로 시작한다.
  if (CurPageID = wpSelectTasks) and not AutoStartCarried then
  begin
    AutoStartCarried := True;
    if (OldUninstaller() <> '') and not RegValueExists(HKCU, '{#RunKey}', '{#OldRunValue}') then
      WizardSelectTasks('!autostart');
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Old: String;
  Code: Integer;
begin
  // 업데이트: 실행 중인 앱을 끝내야 exe 를 바꿀 수 있다.
  StopApp('{#AppExe}');
  // 이름이 바뀌기 전 버전은 제거한다. 설정 폴더(%APPDATA%\RunCat-Rust)는 남고, 새 앱이 처음 켜질 때 옮긴다.
  Old := OldUninstaller();
  if Old <> '' then
  begin
    StopApp('runcat.exe');
    Exec(Old, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // 앱 메뉴에서 켠 자동 실행 · 알림 등록도 지운다. 설정(%APPDATA%\TrayPaws)은 남긴다.
    RegDeleteValue(HKCU, '{#RunKey}', '{#RunValue}');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#AppUserModelID}');
  end;
end;
