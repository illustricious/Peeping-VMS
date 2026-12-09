//! Embeds the icon and version info into the Windows exe with windres (LLVM-MinGW).
use std::path::PathBuf;
use std::process::Command;

fn windres() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>());
    let winget = std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Microsoft/WinGet/Packages"))
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains("LLVM-MinGW"))
        .filter_map(|e| std::fs::read_dir(e.path()).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path().join("bin"));
    on_path.chain(winget).map(|d| d.join("x86_64-w64-mingw32-windres.exe")).find(|p| p.is_file())
}

fn main() {
    println!("cargo:rerun-if-changed=assets/peeping.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Some(tool) = windres() else {
        println!("cargo:warning=windres not found, building the exe without an icon");
        return;
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let icon = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("assets/peeping.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = version.replace('.', ",") + ",0";
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "illustricious"
      VALUE "ProductName", "Peeping"
      VALUE "FileDescription", "Peeping"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "/")
    );
    let (source, object) = (out.join("app.rc"), out.join("app.o"));
    std::fs::write(&source, script).unwrap();
    let status = Command::new(tool).arg("-i").arg(&source).args(["-O", "coff", "-o"]).arg(&object).status();
    if status.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg-bins={}", object.display());
    } else {
        println!("cargo:warning=windres failed, building the exe without an icon");
    }
}
