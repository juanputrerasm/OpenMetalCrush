//! The Windows exe's resources: the version information Explorer's Properties shows and, when the packaging script
//! names one (`OMC_WIN_ICON`, a .ico built from OpenMTM2's icon art by tools/release/package-windows.sh), the icon.
//! Other targets get nothing. Cross builds compile the script with llvm-rc (`RC` or on the PATH). The name and version
//! come from src/product.rs.

use std::{env, fs, path::PathBuf};

// The name and version from their one place.
#[allow(dead_code)]
#[path = "src/product.rs"]
mod product;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=OMC_WIN_ICON");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let (name, version) = (product::NAME, product::VERSION);
    let part = |name: &str| env::var(name).ok().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
    let numbers = format!("{},{},{},0", part("CARGO_PKG_VERSION_MAJOR"), part("CARGO_PKG_VERSION_MINOR"), part("CARGO_PKG_VERSION_PATCH"));
    let icon = env::var("OMC_WIN_ICON").ok().filter(|p| !p.is_empty()).map(PathBuf::from);
    let mut rc = String::new();
    if let Some(icon) = &icon {
        println!("cargo:rerun-if-changed={}", icon.display());
        let path = icon.canonicalize().unwrap_or_else(|e| panic!("OMC_WIN_ICON {}: {e}", icon.display()));
        // The first icon in the file is the one Explorer shows for the exe.
        rc.push_str(&format!("1 ICON \"{}\"\n", path.display().to_string().replace('\\', "\\\\")));
    }
    rc.push_str(&format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{name}, an OpenMTM2 port"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "openmetalcrush"
      VALUE "OriginalFilename", "openmetalcrush.exe"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    ));
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("openmetalcrush.rc");
    fs::write(&out, rc).unwrap();
    // A release (an icon asked for) must get its resources; a development build without a resource compiler goes on
    // without them.
    let result = embed_resource::compile(&out, embed_resource::NONE);
    if icon.is_some() {
        result.manifest_required().unwrap();
    } else if let Err(e) = result.manifest_optional() {
        panic!("{e}");
    }
}
