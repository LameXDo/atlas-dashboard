//! Links the pieces Windows needs that Cargo does not handle by itself.
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=libs");
    println!("cargo:rerun-if-changed=assets/atlas.ico");
    // The GNU version of Rust has no import library for shlwapi, which a
    // dependency needs. `libs/` holds the copy from the `winapi` crate.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        println!("cargo:rustc-link-search=native={}/libs", env!("CARGO_MANIFEST_DIR"));
    }
    if env::var("CARGO_CFG_WINDOWS").is_ok() {
        let object = Path::new(&env::var("OUT_DIR").unwrap()).join("icon.o");
        fs::write(&object, icon_object(&fs::read("assets/atlas.ico").unwrap())).unwrap();
        println!("cargo:rustc-link-arg-bins={}", object.display());
    }
}

fn put16(b: &mut Vec<u8>, v: usize) {
    b.extend((v as u16).to_le_bytes());
}
fn put32(b: &mut Vec<u8>, v: usize) {
    b.extend((v as u32).to_le_bytes());
}

/// Wraps an .ico in a linkable object file, which is normally the job of a
/// resource compiler that this toolchain does not include.
fn icon_object(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
    let count = u16_at(4);

    // The images, then the list that describes them with ids 1..=count.
    let mut list = ico[..6].to_vec();
    let mut items: Vec<Vec<u8>> = Vec::new();
    for i in 0..count {
        let e = 6 + 16 * i;
        let (size, at) = (u32_at(e + 8), u32_at(e + 12));
        items.push(ico[at..at + size].to_vec());
        list.extend(&ico[e..e + 12]);
        put16(&mut list, i + 1);
    }
    items.push(list);

    // Three levels of folders: type, id, language.
    const FOLDER: usize = 0x8000_0000;
    let folder = |b: &mut Vec<u8>, entries: &[(usize, usize)]| {
        b.extend([0; 14]);
        put16(b, entries.len());
        for (id, offset) in entries {
            put32(b, *id);
            put32(b, *offset);
        }
    };
    let icons_at = 16 + 8 * 2;
    let group_at = icons_at + 16 + 8 * count;
    let languages_at = group_at + 16 + 8;
    let entries_at = languages_at + 24 * items.len();
    let mut data_at = entries_at + 16 * items.len();
    let language = |i: usize| FOLDER | (languages_at + 24 * i);

    let mut rsrc = Vec::new();
    folder(&mut rsrc, &[(3, FOLDER | icons_at), (14, FOLDER | group_at)]);
    folder(&mut rsrc, &(0..count).map(|i| (i + 1, language(i))).collect::<Vec<_>>());
    folder(&mut rsrc, &[(1, language(count))]);
    for i in 0..items.len() {
        folder(&mut rsrc, &[(1033, entries_at + 16 * i)]);
    }
    for item in &items {
        put32(&mut rsrc, data_at);
        put32(&mut rsrc, item.len());
        rsrc.extend([0; 8]);
        data_at += item.len().next_multiple_of(8);
    }
    for item in &items {
        rsrc.extend(item);
        rsrc.resize(rsrc.len() + item.len().next_multiple_of(8) - item.len(), 0);
    }

    let relocations_at = 20 + 40 + rsrc.len();
    let mut o = Vec::new();
    // File header: x64, one section, one symbol.
    put16(&mut o, 0x8664);
    put16(&mut o, 1);
    put32(&mut o, 0);
    put32(&mut o, relocations_at + 10 * items.len());
    put32(&mut o, 1);
    put32(&mut o, 0);
    // Section header.
    o.extend(b".rsrc\0\0\0");
    o.extend([0; 8]);
    put32(&mut o, rsrc.len());
    put32(&mut o, 60);
    put32(&mut o, relocations_at);
    put32(&mut o, 0);
    put16(&mut o, items.len());
    put16(&mut o, 0);
    put32(&mut o, 0x4040_0040);
    o.extend(rsrc);
    // Each data entry holds an address that the linker fills in.
    for i in 0..items.len() {
        put32(&mut o, entries_at + 16 * i);
        put32(&mut o, 0);
        put16(&mut o, 3);
    }
    o.extend(b".rsrc\0\0\0");
    put32(&mut o, 0);
    put16(&mut o, 1);
    put16(&mut o, 0);
    o.extend([3, 0]);
    put32(&mut o, 4);
    o
}
