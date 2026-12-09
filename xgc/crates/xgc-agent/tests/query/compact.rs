use serde_json::{json, Value as Json};
use xgc_agent::{Agent, Mcp};
use xgc_base::EntityId;
use xgc_reflect::Component;
use xgc_world::{AnimationState, EntityData, Name, Parent, Value, Velocity};

use super::{call, component, entity, mcp_request, mcp_text, restore, result};

const FIRST_ID: u64 = 9_007_199_254_740_993;
const PAGE_SIZE: usize = 32;

fn page_entity(index: usize) -> EntityData {
    let page = index / PAGE_SIZE;
    let row = index % PAGE_SIZE;
    let mut data = EntityData::new(EntityId::from_raw(FIRST_ID + index as u64));
    if index != 0 {
        data.components.push(component(
            Parent::ID,
            &[("entity", Value::Entity(FIRST_ID))],
        ));
    }
    if row != 2 {
        // 甲和申的 UTF-8 前两个字节相同，按字节取公共前缀容易截在字符中间。
        let prefix = ["雪原🧭巡逻小队/北部营地/", "海港⚓巡逻小队/南部营地/"][page];
        let suffix = if row % 2 == 0 { '甲' } else { '申' };
        let name = format!("{prefix}{suffix}{row}");
        data.components
            .push(component(Name::ID, &[("value", Value::String(name))]));
    }
    let parameters = if row == 2 {
        Value::Map(Default::default())
    } else {
        Value::Map([("巡逻速度".into(), Value::F64(1.25))].into())
    };
    data.components
        .push(component(AnimationState::ID, &[("parameters", parameters)]));
    if row != 2 {
        let linear = if (3..5).contains(&row) {
            [0.0; 3]
        } else {
            let zero = if (row + page) % 2 == 0 { -0.0 } else { 0.0 };
            [zero, 12.5, -7.25]
        };
        data.components
            .push(component(Velocity::ID, &[("linear", Value::Vec3(linear))]));
    }
    data
}

fn mcp_query(mcp: &mut Mcp, params: Json) -> Json {
    let reply = mcp
        .handle_line(&mcp_request("world_query", params))
        .unwrap();
    let response: Json = serde_json::from_str(&reply).unwrap();
    serde_json::from_str(mcp_text(&response)).unwrap()
}

fn assert_decodes_to(compact: &Json, plain: &Json) {
    let mut columns = compact["columns"].as_array().unwrap().clone();
    let mut rows = compact["rows"].as_array().unwrap().clone();
    for (index, column) in columns.iter_mut().enumerate() {
        let metadata = column.as_object_mut().unwrap();
        let prefix = metadata.remove("prefix");
        let dictionary = metadata.remove("dictionary");
        if prefix.is_none() && dictionary.is_none() {
            continue;
        }
        assert!(prefix.is_none() || dictionary.is_none(), "{metadata:?}");
        assert_ne!(metadata["type"], "entity");
        for row in &mut rows {
            // 短行末尾没有格，显式的 null 也不能解作字典索引或空后缀。
            let Some(cell) = row.as_array_mut().unwrap().get_mut(index) else {
                continue;
            };
            if cell.is_null() {
                continue;
            }
            if let Some(prefix) = &prefix {
                *cell = json!(format!(
                    "{}{}",
                    prefix.as_str().unwrap(),
                    cell.as_str().unwrap()
                ));
            } else if let Some(dictionary) = &dictionary {
                let slot = usize::try_from(cell.as_u64().unwrap()).unwrap();
                *cell = dictionary.as_array().unwrap()[slot].clone();
            }
        }
    }
    assert_eq!(columns, *plain["columns"].as_array().unwrap());
    assert_eq!(rows, *plain["rows"].as_array().unwrap());
    for key in ["revision", "total", "offset", "next_offset"] {
        assert_eq!(compact[key], plain[key], "{key}");
    }
}

#[test]
fn page_encodings_round_trip_over_mcp() {
    let mut agent = Agent::new();
    restore(
        &mut agent,
        (0..2 * PAGE_SIZE).rev().map(page_entity).collect(),
    );
    let mut mcp = Mcp::from_agent(agent);
    for include_defaults in [false, true] {
        let mut cursor = Json::Null;
        for page in 0..2 {
            let start = page * PAGE_SIZE;
            let mut params = json!({
                "format": "columns", "offset": start, "limit": PAGE_SIZE,
                "select": ["core.parent:entity", "core.name:value", "animation.state:parameters", "core.velocity:linear"],
                "include_defaults": include_defaults,
            });
            let plain = mcp_query(&mut mcp, params.clone());
            params.as_object_mut().unwrap().remove("offset");
            params["format"] = json!("compact");
            params["cursor"] = cursor;
            let compact = mcp_query(&mut mcp, params);
            let columns = &compact["columns"];
            let rows = compact["rows"].as_array().unwrap();
            assert_eq!(rows.len(), PAGE_SIZE);
            for (slot, row) in rows.iter().enumerate() {
                assert_eq!(row[0], (FIRST_ID + (start + slot) as u64).to_string());
                if start + slot != 0 {
                    assert_eq!(row[1], FIRST_ID.to_string());
                }
            }
            assert!(!columns[2]["prefix"].as_str().unwrap().is_empty());
            assert_eq!(rows[2][2], Json::Null);
            assert_eq!(columns[3]["dictionary"][0], json!({"巡逻速度": 1.25}));
            let vectors = columns[4]["dictionary"].as_array().unwrap();
            assert_eq!(vectors.len(), if include_defaults { 3 } else { 2 });
            // JSON 数值相等会把正负零视作相等。两页交换首次出现顺序，分别核对位模式和索引。
            let zeros = if page == 0 {
                [-0.0_f64, 0.0]
            } else {
                [0.0_f64, -0.0]
            };
            for (slot, zero) in zeros.into_iter().enumerate() {
                assert_eq!(rows[slot][4], slot);
                assert_eq!(vectors[slot][0].as_f64().unwrap().to_bits(), zero.to_bits());
            }
            assert_eq!(rows[2].get(4), Some(&Json::Null));
            if !include_defaults {
                assert_eq!(columns[3]["default_rows"], json!([[2, 3]]));
                assert_eq!(columns[4]["default_rows"], json!([[3, 5]]));
                assert_eq!(rows[2].get(3), Some(&Json::Null));
                assert!(rows[3].get(4).is_none());
                assert!(rows[4].get(4).is_none());
            }
            assert_decodes_to(&compact, &plain);
            cursor = compact["next_cursor"].clone();
            if page == 0 {
                assert!(cursor.is_string());
            } else {
                assert_eq!(compact.get("next_cursor"), Some(&Json::Null));
            }
        }
    }
}

#[test]
fn requires_select_and_skips_unprofitable_encodings() {
    let mut agent = Agent::new();
    restore(&mut agent, vec![entity(FIRST_ID, 0.5)]);
    for params in [
        json!({"format": "compact"}),
        json!({"format": "compact", "select": null}),
    ] {
        let response = call(&mut agent, "world.query", params);
        assert_eq!(response["error"]["code"], -32000);
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap()
                .contains("select"),
            "{response}"
        );
    }
    // 单个名字和向量没有重复，附带前缀或字典只会增加回包大小。
    let mut params =
        json!({"format": "columns", "select": ["core.name:value", "core.transform:position"]});
    let plain = result(&mut agent, "world.query", params.clone());
    params["format"] = json!("compact");
    let compact = result(&mut agent, "world.query", params);
    assert_eq!(compact["columns"], plain["columns"]);
    assert_eq!(compact["rows"], plain["rows"]);
}
