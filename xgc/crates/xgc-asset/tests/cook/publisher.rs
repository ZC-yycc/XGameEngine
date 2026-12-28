//! 文件表相同的两版也可能有不同关卡顺序。发布者必须为实际装载的清单签名。

use super::{catalog, cook_project, fs, pack_fixture, verify_manifest, write_world, Fixture};
use xgc_asset::publisher::{generate_key, sign_package, PublisherProof};
use xgc_asset::verify_manifest_with_file;

#[test]
fn repacking_just_the_catalog_requires_a_fresh_signature_before_selection() {
    let f = Fixture::with_scene_scripts();
    let key = f.0.join("offline.pk8");
    let sig = f.0.join("frozen.sig");
    let public = generate_key(&key).unwrap();
    let frozen = pack_fixture(&f, catalog(), write_world).unwrap();
    assert_eq!(public, sign_package(&f.output(), &key, &sig).unwrap());
    let proof = PublisherProof::read(&public, &sig).unwrap();
    let verified = verify_manifest_with_file(&f.output(), Some(&proof), |_| Some("a.lua"))
        .unwrap()
        .unwrap();
    assert_eq!(verified.manifest, frozen);
    assert_eq!(verified.selected_bytes.unwrap(), b"return 'A'");
    let mut scenes = catalog();
    scenes.build_order.reverse();
    let candidate = pack_fixture(&f, scenes, write_world).unwrap();
    assert_eq!(candidate.files, frozen.files);
    assert_ne!(candidate.signature, frozen.signature);
    let error = verify_manifest_with_file(&f.output(), Some(&proof), |_| panic!("验签前不得选关"))
        .unwrap_err();
    assert!(error[0].contains("签名"), "{error:?}");
    // 只认调用方明确指定的签名。重签不能覆盖仍用于回滚的冻结签名。
    assert!(sign_package(&f.output(), &key, &sig).is_err());
    pack_fixture(&f, catalog(), write_world).unwrap();
    let restored = PublisherProof::read(&public, &sig).unwrap();
    verify_manifest_with_file(&f.output(), Some(&restored), |_| None)
        .unwrap()
        .unwrap();
}

#[test]
fn signing_and_verification_both_require_the_entire_asset_package() {
    let f = Fixture::with_scene_scripts();
    let key = f.0.join("offline.pk8");
    let sig = f.0.join("asset.sig");
    let public = generate_key(&key).unwrap();
    let out = f.output();
    let original = cook_project(&f.source(), &out).unwrap();
    let nested = out.join("asset.sig");
    let misplaced = out.join("private.pk8");
    assert!(generate_key(&misplaced).is_err());
    assert!(!misplaced.exists());
    assert!(sign_package(&out, &key, &nested).is_err());
    assert!(!nested.exists());
    sign_package(&out, &key, &sig).unwrap();
    assert_eq!(Some(original), verify_manifest(&out).unwrap());
    let proof = PublisherProof::read(&public, &sig).unwrap();
    fs::write(out.join("b.lua"), b"return 'C'").unwrap();
    let rejected = f.0.join("invalid.sig");
    assert!(sign_package(&out, &key, &rejected).is_err());
    assert!(!rejected.exists());
    let err = verify_manifest_with_file(&out, Some(&proof), |_| Some("a.lua")).unwrap_err();
    assert!(err[0].contains("b.lua"), "{err:?}");
}

#[test]
fn external_credentials_must_be_well_formed_and_outputs_are_exclusive() {
    let f = Fixture::with_scene_scripts();
    let key = f.0.join("offline.pk8");
    let sig = f.0.join("asset.sig");
    let public = generate_key(&key).unwrap();
    assert!(generate_key(&key).is_err());
    cook_project(&f.source(), &f.output()).unwrap();
    assert_eq!(sign_package(&f.output(), &key, &sig).unwrap(), public);
    assert_eq!(fs::metadata(&sig).unwrap().len(), 64);
    for invalid in ["ff", &"z".repeat(64), &"汉".repeat(22)] {
        assert!(PublisherProof::read(invalid, &sig).is_err());
    }
    for length in [0, 63, 65, 4096] {
        fs::write(&sig, vec![0; length]).unwrap();
        assert!(PublisherProof::read(&public, &sig).is_err());
    }
    fs::write(&key, b"invalid test credential").unwrap();
    let err = sign_package(&f.output(), &key, &f.0.join("invalid.sig")).unwrap_err();
    assert!(!err.contains("invalid test credential"));
    assert!(!f.0.join("invalid.sig").exists());
}
