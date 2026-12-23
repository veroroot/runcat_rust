; RunCat Windows 설치 파일 (Inno Setup 6)
;   iscc /DAppVersion=0.2.0 /DSourceExe=..\target\release\runcat.exe installer\runcat.iss
;
; - 관리자 권한 없이 사용자 폴더(%LOCALAPPDATA%\Programs\RunCat)에 설치
; - 시작 메뉴 바로가기에 AppUserModelID 를 붙여 토스트 알림이 "RunCat" 으로 보이게 한다
; - "Windows 시작 시 자동 실행" 선택 (앱 메뉴의 같은 설정과 같은 레지스트리 값)
; - 설치 · 제거 전에 실행 중인 RunCat 을 끝낸다

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\runcat.exe"
#endif

#define AppName "RunCat"
#define AppExe "runcat.exe"
; src/notify/windows.rs 의 APP_ID 와 같아야 한다
#define AppUserModelID "RunCat.Rust"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"
#define RunValue "RunCat-Rust"

[Setup]
AppId={{8F4E2B1C-6A3D-4C7E-9B5A-2D1F0E8C7A63}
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
OutputBaseFilename=RunCat-Setup-{#AppVersion}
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
korean.LaunchNow=RunCat 실행
english.LaunchNow=Launch RunCat

[Tasks]
Name: "autostart"; Description: "{cm:AutoStart}"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

; 0.3.9 ~ 0.3.10 이 넣던 고양이 그림의 라이선스 (그림이 없어져 필요 없음)
[InstallDelete]
Type: files; Name: "{app}\RunCat-LICENSE.txt"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelID}"

[Registry]
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "{#RunValue}"; ValueData: """{app}\{#AppExe}"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchNow}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM {#AppExe}"; Flags: runhidden; RunOnceId: "StopRunCat"

[Code]
procedure StopRunCat();
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  // 업데이트: 실행 중인 RunCat 을 끝내야 exe 를 바꿀 수 있다.
  StopRunCat();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    // 앱 메뉴에서 켠 자동 실행 · 알림 등록도 지운다. 설정(%APPDATA%\RunCat-Rust)은 남긴다.
    RegDeleteValue(HKCU, '{#RunKey}', '{#RunValue}');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\AppUserModelId\{#AppUserModelID}');
  end;
end;
