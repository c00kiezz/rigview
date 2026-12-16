// Builds rigview.ico from src/app_icon.rs and embeds it in the Windows .exe.

#[path = "src/app_icon.rs"]
mod app_icon;

fn main() {
    println!("cargo:rerun-if-changed=src/app_icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("rigview.ico");
    std::fs::write(&ico, ico_file(&[256, 48, 32, 16])).unwrap();
    winresource::WindowsResource::new()
        .set_icon(ico.to_str().unwrap())
        // What Task Manager and Rigview's own Apps page call it.
        .set("FileDescription", "Rigview")
        .set("ProductName", "Rigview")
        .compile()
        .unwrap();
}

/// A .ico with one 32-bit uncompressed image per size.
fn ico_file(sizes: &[u32]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes.iter().map(|&s| bmp_entry(s)).collect();
    let mut out = Vec::new();
    out.extend(0u16.to_le_bytes()); // reserved
    out.extend(1u16.to_le_bytes()); // type: icon
    out.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let dim = if s >= 256 { 0 } else { s as u8 }; // 0 means 256
        out.extend([dim, dim, 0, 0]);
        out.extend(1u16.to_le_bytes()); // planes
        out.extend(32u16.to_le_bytes()); // bits per pixel
        out.extend((img.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += img.len() as u32;
    }
    images.into_iter().for_each(|img| out.extend(img));
    out
}

fn bmp_entry(size: u32) -> Vec<u8> {
    let rgba = app_icon::rgba(size);
    let mask_row = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    for v in [40u32, size, size * 2] {
        out.extend(v.to_le_bytes()); // header size, width, height (doubled: color + mask)
    }
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0u8; 24]); // no compression, sizes and palette unused
    for row in (0..size).rev() {
        // BMP rows go bottom-up, pixels as BGRA.
        for px in rgba[(row * size * 4) as usize..((row + 1) * size * 4) as usize].chunks(4) {
            out.extend([px[2], px[1], px[0], px[3]]);
        }
    }
    out.extend(vec![0u8; (mask_row * size) as usize]); // AND mask unused with 32-bit alpha
    out
}
