//! Bakes the app icon and version details into `glint.exe` as Windows resources.
//!
//! The resources are written straight into a `.res` file, which the MSVC linker takes as an
//! input, so no resource compiler from the Windows SDK is needed.

#[allow(dead_code, reason = "the build only needs the drawing function")]
#[path = "../glint-shell/src/icon_art.rs"]
mod icon_art;

use std::io::Cursor;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const ICON_SIZES: [u32; 7] = [16, 20, 24, 32, 48, 64, 256];
const LANGUAGE_NEUTRAL: u16 = 0;
const LANGUAGE_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../glint-shell/src/icon_art.rs");
    let mut res = Vec::new();
    resource(&mut res, 0, 0, 0, 0, &[]);

    let mut group = Vec::new();
    group.extend_from_slice(&0u16.to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&u16::try_from(ICON_SIZES.len()).unwrap().to_le_bytes());
    for (index, size) in ICON_SIZES.into_iter().enumerate() {
        let png = icon_png(size);
        let id = u16::try_from(index + 1).unwrap();
        resource(&mut res, RT_ICON, id, 0x1010, LANGUAGE_NEUTRAL, &png);
        let side = u8::try_from(size).unwrap_or(0);
        group.extend_from_slice(&[side, side, 0, 0]);
        group.extend_from_slice(&1u16.to_le_bytes());
        group.extend_from_slice(&32u16.to_le_bytes());
        group.extend_from_slice(&u32::try_from(png.len()).unwrap().to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut res, RT_GROUP_ICON, 1, 0x1030, LANGUAGE_NEUTRAL, &group);
    resource(
        &mut res,
        RT_VERSION,
        1,
        0x0030,
        LANGUAGE_EN_US,
        &version_info(),
    );

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("glint.res");
    std::fs::write(&out, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

fn icon_png(size: u32) -> Vec<u8> {
    let bgra = icon_art::app_icon_pixels(size);
    let rgba: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    let image = image::RgbaImage::from_raw(size, size, rgba).unwrap();
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

/// Appends one resource: a header naming it by ordinal type and id, then its data.
fn resource(res: &mut Vec<u8>, kind: u16, id: u16, flags: u16, language: u16, data: &[u8]) {
    let mut header = Vec::new();
    header.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
    header.extend_from_slice(&32u32.to_le_bytes());
    header.extend_from_slice(&0xFFFFu16.to_le_bytes());
    header.extend_from_slice(&kind.to_le_bytes());
    header.extend_from_slice(&0xFFFFu16.to_le_bytes());
    header.extend_from_slice(&id.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&flags.to_le_bytes());
    header.extend_from_slice(&language.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&header);
    res.extend_from_slice(data);
    while !res.len().is_multiple_of(4) {
        res.push(0);
    }
}

/// A `VS_VERSIONINFO` block with the file and product version and the usual strings.
fn version_info() -> Vec<u8> {
    let version: Vec<u16> = env!("CARGO_PKG_VERSION")
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .chain(std::iter::repeat(0))
        .take(4)
        .collect();
    let ms = (u32::from(version[0]) << 16) | u32::from(version[1]);
    let ls = (u32::from(version[2]) << 16) | u32::from(version[3]);
    let mut fixed = Vec::new();
    for value in [
        0xFEEF_04BDu32,
        0x0001_0000,
        ms,
        ls,
        ms,
        ls,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ] {
        fixed.extend_from_slice(&value.to_le_bytes());
    }
    let text = env!("CARGO_PKG_VERSION");
    let strings = [
        ("CompanyName", "Glint"),
        ("FileDescription", "Glint"),
        ("FileVersion", text),
        ("InternalName", "glint"),
        ("LegalCopyright", "GPL-3.0-or-later"),
        ("OriginalFilename", "glint.exe"),
        ("ProductName", "Glint"),
        ("ProductVersion", text),
    ];
    let entries: Vec<Vec<u8>> = strings
        .iter()
        .map(|(key, value)| {
            let mut words: Vec<u16> = value.encode_utf16().collect();
            words.push(0);
            let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
            block(key, u16::try_from(words.len()).unwrap(), 1, &bytes, &[])
        })
        .collect();
    let table = block("040904B0", 0, 1, &[], &entries);
    let string_info = block("StringFileInfo", 0, 1, &[], &[table]);
    let translation = block("Translation", 4, 0, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let var_info = block("VarFileInfo", 0, 1, &[], &[translation]);
    block(
        "VS_VERSION_INFO",
        u16::try_from(fixed.len()).unwrap(),
        0,
        &fixed,
        &[string_info, var_info],
    )
}

/// One node of the version tree: length, value length, type, key, padding, value, children.
fn block(key: &str, value_length: u16, kind: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut node = vec![0, 0];
    node.extend_from_slice(&value_length.to_le_bytes());
    node.extend_from_slice(&kind.to_le_bytes());
    for word in key.encode_utf16().chain(Some(0)) {
        node.extend_from_slice(&word.to_le_bytes());
    }
    pad(&mut node);
    node.extend_from_slice(value);
    for child in children {
        pad(&mut node);
        node.extend_from_slice(child);
    }
    let length = u16::try_from(node.len()).unwrap();
    node[..2].copy_from_slice(&length.to_le_bytes());
    node
}

fn pad(bytes: &mut Vec<u8>) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
}
