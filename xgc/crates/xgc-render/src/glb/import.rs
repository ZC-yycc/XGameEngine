//! 把编辑器已核对过的单缓冲 glTF 和 PNG 合成为标准 GLB。模型解码仍走运行时入口。
use super::{encode_glb, load_glb_bytes, Mesh, MeshError};
use serde_json::{json, Value};

pub fn decode_glb(bytes: &[u8]) -> Result<Mesh, MeshError> {
    load_glb_bytes(bytes, None)
}

/// 外链由调用者从同一次输入快照提供。禁止在编码过程中再去模型目录补读一份文件。
pub fn bake_gltf(
    source: &[u8],
    include_animations: bool,
    mut read: impl FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let mut data: Value =
        serde_json::from_slice(source).map_err(|e| format!("Invalid glTF JSON. {e}"))?;
    if data["asset"]["version"] != "2.0" {
        return Err("Expected a glTF 2.0 file.".into());
    }
    let root = data.as_object_mut().ok_or("Expected a glTF document.")?;
    let buffer = root
        .get_mut("buffers")
        .and_then(Value::as_array_mut)
        .filter(|b| b.len() == 1)
        .and_then(|b| b[0].as_object_mut())
        .ok_or("Expected a single external buffer.")?;
    let uri = buffer.remove("uri").ok_or("Missing buffer URI.")?;
    let uri = uri.as_str().ok_or("Invalid buffer URI.")?;
    let mut bin = read(uri)?;
    if buffer.get("byteLength").and_then(Value::as_u64) != Some(bin.len() as u64) {
        return Err(format!("Buffer length does not match the document. {uri}"));
    }
    let views = root
        .get("bufferViews")
        .and_then(Value::as_array)
        .ok_or("Missing buffer views.")?;
    for view in views {
        let start = view.get("byteOffset").map_or(Some(0), Value::as_u64);
        let end = start.and_then(|s| s.checked_add(view["byteLength"].as_u64()?));
        if view["buffer"].as_u64() != Some(0) || end.is_none_or(|n| n > bin.len() as u64) {
            return Err(format!("Invalid buffer view. {uri}"));
        }
    }
    // 先固定旧视图数，避免把坏索引误指向随后附加的图像。
    let base = views.len();
    let mut added = Vec::new();
    if let Some(images) = root.get_mut("images") {
        for image in images.as_array_mut().ok_or("Invalid image list.")? {
            let image = image.as_object_mut().ok_or("Invalid image entry.")?;
            if let Some(index) = image.get("bufferView") {
                if image.contains_key("uri") || index.as_u64().is_none_or(|i| i >= base as u64) {
                    return Err("Invalid embedded image reference.".into());
                }
                continue;
            }
            let uri = image.remove("uri").ok_or("Missing image URI.")?;
            let uri = uri.as_str().ok_or("Invalid image URI.")?;
            let bytes = read(uri)?;
            crate::texture_data::TextureData::from_png(&bytes)
                .map_err(|_| format!("Cannot decode PNG. {uri}"))?;
            pad(&mut bin);
            image.insert("mimeType".into(), json!("image/png"));
            image.insert("bufferView".into(), json!(base + added.len()));
            added.push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":bytes.len()}));
            bin.extend_from_slice(&bytes);
        }
    }
    root.get_mut("bufferViews")
        .and_then(Value::as_array_mut)
        .unwrap()
        .extend(added);
    if !include_animations {
        root.remove("animations");
    }
    data["buffers"][0]["byteLength"] = json!(bin.len());
    pad(&mut bin);
    let text = serde_json::to_string(&data).map_err(|e| e.to_string())?;
    if text.len().saturating_add(bin.len()).saturating_add(31) > u32::MAX as usize {
        return Err("Output exceeds the GLB size limit.".into());
    }
    Ok(encode_glb(&text, &bin))
}

fn pad(bin: &mut Vec<u8>) {
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
}
