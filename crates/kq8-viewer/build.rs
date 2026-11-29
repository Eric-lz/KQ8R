//! Embeds `assets/kq8r.ico` as a Windows `.res` resource for `kq8r.exe` on MSVC targets.

use std::path::PathBuf;

fn push_res_header(out: &mut Vec<u8>, data_size: u32, type_id: u16, name_id: u16, mem_flags: u16, lang_id: u16) {
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&type_id.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&name_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&mem_flags.to_le_bytes());
    out.extend_from_slice(&lang_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
}

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn u16_le(bytes: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([bytes[off], bytes[off + 1]])
}

fn u32_le(bytes: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
}

fn build_res_from_ico(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "kq8r.ico too short");
    assert_eq!(u16_le(ico, 0), 0, "invalid ICONDIR reserved word");
    assert_eq!(u16_le(ico, 2), 1, "expected ICO type 1");
    let count = u16_le(ico, 4) as usize;
    assert!(count >= 1, "kq8r.ico must contain at least one icon image");
    assert!(ico.len() >= 6 + count * 16, "truncated ICONDIRENTRY table");

    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const MEM_FLAGS: u16 = 0x1030;
    const LANG_EN_US: u16 = 0x0409;

    let mut res = Vec::new();
    // Standard 32-byte empty header required at the start of a 32-bit `.res` file.
    push_res_header(&mut res, 0, 0, 0, 0, 0);

    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes());
    grp.extend_from_slice(&1u16.to_le_bytes());
    grp.extend_from_slice(&(count as u16).to_le_bytes());

    for i in 0..count {
        let entry_off = 6 + i * 16;
        let bytes_in_res = u32_le(ico, entry_off + 8) as usize;
        let image_off = u32_le(ico, entry_off + 12) as usize;
        let payload = &ico[image_off..image_off + bytes_in_res];
        let icon_id = u16::try_from(i + 1).expect("too many icons in ico");

        push_res_header(&mut res, payload.len() as u32, RT_ICON, icon_id, MEM_FLAGS, LANG_EN_US);
        res.extend_from_slice(payload);
        pad4(&mut res);

        grp.extend_from_slice(&ico[entry_off..entry_off + 12]);
        grp.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_res_header(&mut res, grp.len() as u32, RT_GROUP_ICON, 1, MEM_FLAGS, LANG_EN_US);
    res.extend_from_slice(&grp);
    pad4(&mut res);
    res
}

fn main() {
    println!("cargo:rerun-if-changed=assets/kq8r.ico");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("assets").join("kq8r.ico");
    let ico_bytes = std::fs::read(&ico_path).unwrap_or_else(|e| panic!("failed to read {}: {e}", ico_path.display()));
    let res_bytes = build_res_from_ico(&ico_bytes);

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join("kq8r_icon.res");
    std::fs::write(&res_path, res_bytes).unwrap_or_else(|e| panic!("failed to write {}: {e}", res_path.display()));

    println!("cargo:rustc-link-arg-bin=kq8r={}", res_path.display());
}
