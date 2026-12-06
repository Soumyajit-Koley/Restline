use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());

    slint_build::compile_with_config("ui/main.slint", config).expect("Slint UI compilation failed");

    println!("cargo:rerun-if-changed=ui/main.slint");
    println!("cargo:rerun-if-changed=assets/tray.png");
    println!("cargo:rerun-if-changed=assets/restline.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
        let res_path = out_dir.join("restline.res");
        let ico_bytes =
            fs::read("assets/restline.ico").expect("failed to read assets/restline.ico");
        let res_bytes = build_win32_icon_res(&ico_bytes);
        fs::write(&res_path, res_bytes).expect("failed to write restline.res");
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}

fn push_res_record(buf: &mut Vec<u8>, res_type: u16, res_id: u16, mem_flags: u16, data: &[u8]) {
    let data_size = u32::try_from(data.len()).expect("icon resource exceeds u32");
    buf.extend_from_slice(&data_size.to_le_bytes()); // DataSize
    buf.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes()); // Type prefix (ordinal)
    buf.extend_from_slice(&res_type.to_le_bytes()); // Type ID
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes()); // Name prefix (ordinal)
    buf.extend_from_slice(&res_id.to_le_bytes()); // Name ID
    buf.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    buf.extend_from_slice(&mem_flags.to_le_bytes()); // MemoryFlags
    buf.extend_from_slice(&0x0409u16.to_le_bytes()); // LanguageId (en-US)
    buf.extend_from_slice(&0u32.to_le_bytes()); // Version
    buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    buf.extend_from_slice(data);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn build_win32_icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(
        reserved == 0 && ico_type == 1 && count > 0,
        "unsupported ICO format"
    );
    assert!(ico.len() >= 6 + count * 16, "truncated ICO directory");

    let mut res = Vec::with_capacity(ico.len() + 512);
    // Initial 32-byte empty resource header identifying a 32-bit .res file.
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&[0u8; 16]);

    // Build RT_GROUP_ICON directory (GRPICONDIR + GRPICONDIRENTRY[]) while emitting RT_ICON entries.
    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    group.extend_from_slice(&1u16.to_le_bytes()); // idType (1 = icon)
    group.extend_from_slice(&(count as u16).to_le_bytes()); // idCount

    for i in 0..count {
        let dir = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([dir[8], dir[9], dir[10], dir[11]]) as usize;
        let offset = u32::from_le_bytes([dir[12], dir[13], dir[14], dir[15]]) as usize;
        let img = ico
            .get(offset..offset + size)
            .expect("ICO entry out of bounds");
        let icon_id = (i + 1) as u16;
        // RT_ICON = 3, MOVEABLE | PURE = 0x1010
        push_res_record(&mut res, 3, icon_id, 0x1010, img);

        group.extend_from_slice(&dir[..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    // RT_GROUP_ICON = 14, ID = 1, MOVEABLE | PURE | DISCARDABLE = 0x1030
    push_res_record(&mut res, 14, 1, 0x1030, &group);
    res
}
