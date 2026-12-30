//! 使用独立的临时文件代替 Windows 程序，所有平台都要覆盖包格式和按需读取。
use super::{catalog, fs, pack_fixture, write_world, Fixture};
use xgc_asset::game::{assemble, Archive, GameLaunch};
use xgc_asset::{content_digest, publisher};

fn build() -> (Fixture, GameLaunch) {
    let f = Fixture::with_scene_scripts();
    pack_fixture(&f, catalog(), write_world).unwrap();
    let key = f.0.join("offline.pk8");
    publisher::generate_key(&key).unwrap();
    let mut app = GameLaunch {
        name: "Game".into(),
        version: "1.0.0".into(),
        diagnostics: false,
        icon: false,
        package: String::new(),
        index: String::new(),
        publisher: None,
        grants: vec![],
    };
    assemble(
        &f.output(),
        &f.0,
        &mut app,
        "许可".into(),
        Some(&key),
        |path, _| fs::write(path, b"template").map_err(|e| e.to_string()),
    )
    .unwrap();
    (f, app)
}

#[test]
fn archive_reads_registered_files_without_project_or_cooked_tree() {
    let (f, app) = build();
    fs::remove_dir_all(f.source()).unwrap();
    fs::remove_dir_all(f.output()).unwrap();
    let path = f.0.join("Game.xgpak");
    let archive = Archive::open(&path, Some(&app)).unwrap();
    assert_eq!(archive.notices(), "许可");
    let (_, assets, selected) = archive
        .verify(None, |_| Some("a.lua"))
        .unwrap()
        .into_runtime();
    assert_eq!(selected.unwrap(), b"return 'A'");
    assert_eq!(
        assets.read_file(&assets.resolve("b.lua").unwrap()).unwrap(),
        b"return 'B'"
    );
    assert!(assets.read_file(&path.join("../offline.pk8")).is_err());
    assert!(assets.read_file(&f.0.join("offline.pk8")).is_err());
    #[cfg(windows)]
    assert!(fs::OpenOptions::new().write(true).open(path).is_err());
}

#[test]
fn archive_rejects_forged_signature_and_damaged_payload() {
    let (f, app) = build();
    let path = f.0.join("Game.xgpak");
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    fs::write(&path, &bytes).unwrap();
    assert!(Archive::open(&path, Some(&app))
        .unwrap()
        .verify(None, |_| None)
        .is_err());
    bytes[last] ^= 1;
    // 即使索引摘要被一起重写，独立的发布者校验仍须失败。
    let size = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    let index = &mut bytes[144..144 + size];
    let marker = b"\"proof\":[";
    let digit = index
        .windows(marker.len())
        .position(|w| w == marker)
        .unwrap()
        + marker.len();
    index[digit] = if index[digit] == b'1' { b'2' } else { b'1' };
    // 保证仍然是合法的 u8 数值。
    if index[digit] == b'2' && index[digit + 2].is_ascii_digit() {
        index[digit + 1] = b'0';
    }
    let digest = content_digest(index);
    bytes[16..80].copy_from_slice(digest.as_bytes());
    fs::write(&path, bytes).unwrap();
    assert!(Archive::open(&path, None)
        .err()
        .unwrap()
        .contains("发布者签名"));
}
