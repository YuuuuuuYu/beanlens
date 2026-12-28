//! Windows 실행 파일에 아이콘과 이름, 버전을 넣는다.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../packaging/icon/beanlens.ico");
    #[cfg(windows)]
    windows();
}

#[cfg(windows)]
fn windows() {
    let version = env!("CARGO_PKG_VERSION");
    let mut n = version.split(['.', '-']).map(|x| x.parse::<u16>().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    let numbers = format!("{},{},{},0", next(), next(), next());
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/icon/beanlens.ico");
    let icon = icon.canonicalize().expect("beanlens.ico").display().to_string();
    let icon = icon.trim_start_matches(r"\\?\").replace('\\', "\\\\");
    // 1번 아이콘은 탐색기와 작업 표시줄, 그리고 창이 함께 쓴다.
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "beanlens contributors"
      VALUE "FileDescription", "beanlens"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "beanlens-app"
      VALUE "LegalCopyright", "Apache-2.0"
      VALUE "OriginalFilename", "beanlens-app.exe"
      VALUE "ProductName", "beanlens"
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
    let out = std::path::Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("beanlens.rc");
    std::fs::write(&out, rc).expect("beanlens.rc");
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().expect("리소스");
}
