//! Windows: exe 에 아이콘과 버전 정보를 넣는다 (탐색기 · 작업 관리자 · 설치 프로그램에 보임).
//! macOS 에서는 아무것도 하지 않는다 (아이콘은 scripts/bundle.sh 가 .app 에 넣는다).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/AppIcon.ico");
    #[cfg(windows)]
    windows_resources();
}

#[cfg(windows)]
fn windows_resources() {
    use std::path::PathBuf;

    let version = env!("CARGO_PKG_VERSION");
    let mut nums: Vec<u16> = version.split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    nums.resize(3, 0);
    let (a, b, c) = (nums[0], nums[1], nums[2]);

    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon = dir.join("assets").join("AppIcon.ico").display().to_string().replace('\\', "\\\\");
    let rc = format!(
        r#"#include <winver.h>
1 ICON "{icon}"
VS_VERSION_INFO VERSIONINFO
FILEVERSION {a},{b},{c},0
PRODUCTVERSION {a},{b},{c},0
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "TrayPaws"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "traypaws"
      VALUE "OriginalFilename", "traypaws.exe"
      VALUE "ProductName", "TrayPaws"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("traypaws.rc");
    std::fs::write(&out, rc).expect("write traypaws.rc");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_optional()
        .expect("Windows 리소스(아이콘 · 버전) 컴파일 실패");
}
