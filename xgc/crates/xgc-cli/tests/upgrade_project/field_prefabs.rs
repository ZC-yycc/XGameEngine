use super::*;
use serde_json::json;

#[test]
fn upgrades_field_only_prefabs_offline_and_rejects_ambiguous_sources() {
    let temp = Temp::new();
    let source = temp.0.join("before");
    let target = temp.0.join("after");
    let files = fixture(&source);
    write_current_manifest(&source, 150);
    for (name, world) in files {
        let flat = json!({
            "format_version": 8, "kind": "prefab",
            "payload": {"form": "flat", "world": world}
        });
        fs::write(source.join(name), flat.to_string()).unwrap();
    }
    let base = "guid://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let variant = "Prefabs/field.prefab.json";
    fs::write(
        source.join(format!("{NESTED_PREFAB}.meta")),
        format!("(guid: {:?})", &base[7..]),
    )
    .unwrap();
    fs::write(
        source.join(format!("{variant}.meta")),
        r#"(guid: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")"#,
    )
    .unwrap();
    let mut data = json!({
        "format_version": 8, "kind": "prefab",
        "payload": {"form": "variant", "base": base, "overrides": []}
    });
    fs::write(source.join(variant), data.to_string()).unwrap();
    status(&check(&source), 2);
    let before = snapshot(&source);
    status(&migrate(&source, &target, false), 0);
    assert_eq!(snapshot(&source), before);
    status(&check(&target), 0);
    let result = decode_prefab(&fs::read(target.join(variant)).unwrap()).unwrap();
    assert!(matches!(result, PrefabDefinition::Variant { structure, .. } if structure.is_empty()));

    // 不能把旧版本里意外出现的结构表当成可信的新指令。
    data["payload"]["structure"] = json!([]);
    fs::write(source.join(variant), data.to_string()).unwrap();
    let invalid = temp.0.join("invalid");
    assert!(!migrate(&source, &invalid, false).status.success());
    assert!(!invalid.exists());

    // 旧场景来源标记只有一个 ID，无法推断每次挂载的内外层映射。
    let scene = load_world(&source.join(MAIN_WORLD)).unwrap();
    let marked = json!({
        "format_version": 8, "kind": "prefab",
        "payload": {"form": "flat", "world": scene}
    });
    fs::write(source.join(variant), marked.to_string()).unwrap();
    let failure = migrate(&source, &invalid, false);
    assert!(!failure.status.success() && !invalid.exists());
    let error = String::from_utf8_lossy(&failure.stderr);
    assert!(error.contains("prefab.instance"), "{failure:?}");
}
