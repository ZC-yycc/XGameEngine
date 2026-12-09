//! 在同一页的列式投影上省去重复字节，保留实体 ID、缺失值和默认值区间。

use std::collections::HashMap;

use serde_json::Value as Json;

pub(super) fn encode(columns: &mut [Json], rows: &mut [Json]) {
    for (index, column) in columns.iter_mut().enumerate().skip(1) {
        if column["type"] == "entity" {
            continue;
        }
        if column["type"] == "string" {
            if let Some(prefix) = common_prefix(rows, index) {
                for row in rows.iter_mut() {
                    if let Some(Json::String(value)) = row.get_mut(index) {
                        value.replace_range(..prefix.len(), "");
                    }
                }
                column["prefix"] = Json::String(prefix);
                continue;
            }
        }
        if let Some(values) = encode_dictionary(rows, index) {
            column["dictionary"] = Json::Array(values);
        }
    }
}

fn common_prefix(rows: &[Json], index: usize) -> Option<String> {
    let mut values = rows
        .iter()
        .filter_map(|row| row.get(index))
        .filter(|cell| !cell.is_null());
    let mut prefix = values.next()?.as_str()?;
    if prefix.is_empty() {
        return None;
    }
    let mut copies = 0;
    for value in values {
        let value = value.as_str()?;
        if !value.starts_with(prefix) {
            let bytes: usize = prefix
                .chars()
                .zip(value.chars())
                .take_while(|(a, b)| a == b)
                .map(|(c, _)| c.len_utf8())
                .sum();
            prefix = &prefix[..bytes];
            if prefix.is_empty() {
                return None;
            }
        }
        copies += 1;
    }
    // 转义只会拉长前缀。原始 UTF-8 已经省够描述开销时才改写此列。
    (prefix.len().saturating_mul(copies) > ",\"prefix\":\"\"".len()).then(|| prefix.to_owned())
}

fn encode_dictionary(rows: &mut [Json], index: usize) -> Option<Vec<Json>> {
    // 高基数列直接沿用投影。只为低基数列保留索引，避免给唯一值逐一建表。
    const MAX_ENTRIES: usize = 64;
    let mut lookup = HashMap::<Vec<u8>, usize>::new();
    let mut entries = Vec::new();
    let mut cells = Vec::new();
    let mut key = Vec::new();
    let mut original_bytes = 0;
    let mut encoded_bytes = ",\"dictionary\":[]".len();
    for (row_index, row) in rows.iter().enumerate() {
        let Some(value) = row.get(index).filter(|value| !value.is_null()) else {
            continue;
        };
        // 用实际 JSON 字节判等，嵌套数组、对象中的 -0.0 也要与 +0.0 分开。
        key.clear();
        serde_json::to_writer(&mut key, value).ok()?;
        original_bytes += key.len();
        let slot = match lookup.get(key.as_slice()) {
            Some(&slot) => slot,
            None => {
                let slot = entries.len();
                if slot == MAX_ENTRIES {
                    return None;
                }
                lookup.insert(key.clone(), slot);
                entries.push(row_index);
                encoded_bytes += key.len() + usize::from(slot > 0);
                slot
            }
        };
        encoded_bytes += slot.checked_ilog10().unwrap_or(0) as usize + 1;
        cells.push((row_index, slot));
    }
    if encoded_bytes >= original_bytes {
        return None;
    }
    let values = entries
        .into_iter()
        .map(|row| rows[row][index].take())
        .collect();
    for (row, slot) in cells {
        rows[row][index] = Json::from(slot);
    }
    Some(values)
}
