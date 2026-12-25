//! Icône et description des programmes, visibles dans l'Explorateur de Windows.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=assets/sudsuite.ico");
    if env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = version.replace('.', ",");
    let icon = fs::canonicalize("assets/sudsuite.ico").unwrap();
    let icon = icon.to_string_lossy().replace("\\\\?\\", "");
    let icon = icon.replace('\\', "/");
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040C04B0"
    BEGIN
      VALUE "FileDescription", "SudSuite"
      VALUE "ProductName", "SudSuite"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x040C, 1200
  END
END
"#
    );
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("sudsuite.rc");
    fs::write(&path, script).unwrap();
    embed_resource::compile(path, embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
