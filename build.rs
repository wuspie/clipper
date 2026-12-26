//! Writes the icon, the version and the name into the files of both programs. Both crates build with it.
#[path = "app/src/icon.rs"]
mod icon;

use std::path::Path;

/// What Windows asks for, from lists to the largest tiles, at the usual scales of the screen.
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// An `.ico` file: a list of the pictures, and then each as a bitmap, from its bottom row up.
fn ico() -> Vec<u8> {
    let (mut list, mut pictures) = (vec![0, 0, 1, 0, SIZES.len() as u8, 0], Vec::new());
    for size in SIZES {
        let start = pictures.len();
        // The height counts the mask too, which follows and is empty, as there is alpha.
        for number in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            pictures.extend(number.to_le_bytes());
        }
        for row in icon::draw(size).chunks(size as usize * 4).rev() {
            pictures.extend(row.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        pictures.resize(pictures.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
        // 256 is written as 0.
        list.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        list.extend(((pictures.len() - start) as u32).to_le_bytes());
        list.extend(((6 + SIZES.len() * 16 + start) as u32).to_le_bytes());
    }
    list.extend(pictures);
    list
}

fn main() {
    let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("Cargo sets {name}"));
    let (version, about) = (var("CARGO_PKG_VERSION_MAJOR"), var("CARGO_PKG_DESCRIPTION"));
    let file = format!("{}.exe", var("CARGO_PKG_NAME"));
    let text = format!(
        r#"#pragma code_page(65001)
1 ICON "clipper.ico"
1 VERSIONINFO
FILEVERSION {version},0,0,0
PRODUCTVERSION {version},0,0,0
FILEOS 0x40004
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "FileDescription", "{about}"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "{file}"
            VALUE "LegalCopyright", "GPL-3.0-or-later"
            VALUE "OriginalFilename", "{file}"
            VALUE "ProductName", "Clipper"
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
    let out = var("OUT_DIR");
    let path = Path::new(&out).join("version.rc");
    std::fs::write(Path::new(&out).join("clipper.ico"), ico()).expect("OUT_DIR can be written");
    std::fs::write(&path, text).expect("OUT_DIR can be written");
    println!("cargo:rerun-if-changed=../build.rs");
    println!("cargo:rerun-if-changed=../app/src/icon.rs");
    embed_resource::compile(&path, embed_resource::NONE).manifest_required().expect("rc.exe of the Windows SDK");
}
