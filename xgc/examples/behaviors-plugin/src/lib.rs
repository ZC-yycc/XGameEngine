//! XGame 行为插件 的原生 XGC V1 示例。回调描述从回放器读取的同一份作者文件生成。

use std::mem::size_of;
use std::panic::catch_unwind;
use xgc_base::plugin_abi::{
    BehaviorInputV1, BehaviorOutputV1, DescriptorHeaderV1, PluginDescriptorV1, ABI_VERSION,
    CAP_BEHAVIORS, HOOK_DESTROY, HOOK_START, HOOK_UPDATE, LOCAL_YXZ_DEGREES, MAX_LOG_BYTES,
    MAX_STATE_BYTES, OK, WORLD_POSITION,
};

/// `plugin.json` 中作者字段的顺序同 ABI 的字段位置。
struct BehaviorSpec {
    state_len: u32,
    field_count: usize,
    hooks: &'static [(u32, u32, u32)],
}

impl BehaviorSpec {
    fn access(&self, hook: u32) -> Option<(u32, u32)> {
        self.hooks
            .iter()
            .find_map(|&(phase, reads, writes)| (phase == hook).then_some((reads, writes)))
    }
}

include!(concat!(env!("OUT_DIR"), "/behavior_specs.rs"));

const INVALID_INPUT: u32 = 1;
const PANICKED: u32 = 2;
const START_LOG: &str = "Bobber 已接管这个实体的 Y 轴";
const DESTROY_LOG: &str = "Bobber 交还了这个实体";
const STATE_WORD: usize = size_of::<f32>();
const STATE_LEN: usize = 2 * STATE_WORD;
const _: () = assert!(bobber::SPEC.state_len as usize == STATE_LEN);
const _: () = assert!(spinner::SPEC.state_len == 0);
const _: () = assert!(START_LOG.len() <= MAX_LOG_BYTES && DESTROY_LOG.len() <= MAX_LOG_BYTES);

/// # Safety
/// `out` 须按 ABI 对齐且可写 `capacity` 字节，`written` 须指向独立的可写 `u32`。
#[no_mangle]
pub unsafe extern "C" fn xgc_plugin_descriptor_v1(
    out: *mut PluginDescriptorV1,
    capacity: u32,
    written: *mut u32,
) -> u32 {
    let size = size_of::<PluginDescriptorV1>() as u32;
    if written.is_null() {
        return INVALID_INPUT;
    }
    unsafe { written.write(0) };
    if out.is_null() || capacity < size {
        return INVALID_INPUT;
    }
    let descriptor = PluginDescriptorV1 {
        header: DescriptorHeaderV1 {
            struct_size: size,
            abi_version: ABI_VERSION,
            capabilities: CAP_BEHAVIORS,
            reserved: 0,
        },
        metadata_sha256: METADATA_SHA256,
        behavior: Some(behavior),
    };
    unsafe {
        out.write(descriptor);
        written.write(size);
    }
    OK
}

// 入参和出参都由宿主分配。先读首个尺寸，再在完整缓冲上构造 Rust 引用。
unsafe extern "C" fn behavior(
    input: *const BehaviorInputV1,
    out: *mut BehaviorOutputV1,
    capacity: u32,
    written: *mut u32,
) -> u32 {
    let size = size_of::<BehaviorOutputV1>() as u32;
    if written.is_null() {
        return INVALID_INPUT;
    }
    unsafe { written.write(0) };
    if input.is_null() || out.is_null() || capacity < size {
        return INVALID_INPUT;
    }
    if unsafe { input.cast::<u32>().read() } != size_of::<BehaviorInputV1>() as u32 {
        return INVALID_INPUT;
    }
    let input = unsafe { &*input };
    let output = match catch_unwind(|| run(input)) {
        Ok(Some(output)) => output,
        Ok(None) => return INVALID_INPUT,
        Err(_) => return PANICKED,
    };
    unsafe {
        out.write(output);
        written.write(size);
    }
    OK
}

fn run(input: &BehaviorInputV1) -> Option<BehaviorOutputV1> {
    if input.hook == xgc_base::plugin_abi::HOOK_METHOD {
        if input.callback_id != spinner::METHOD_ROTATION_STEP
            || input.field_count as usize != spinner::SPEC.field_count + 1
            || input.read_mask != 0
            || input.state_len != 0
            || input.reserved != 0
        {
            return None;
        }
        let angle = input.fields[spinner::FIELD_SPEED] * input.fields[spinner::SPEC.field_count];
        if !angle.is_finite() {
            return None;
        }
        let mut output = BehaviorOutputV1 {
            struct_size: size_of::<BehaviorOutputV1>() as u32,
            state_len: 4,
            ..Default::default()
        };
        output.state[..4].copy_from_slice(&angle.to_le_bytes());
        return Some(output);
    }
    let spec = match input.callback_id {
        spinner::CALLBACK_ID => spinner::SPEC,
        bobber::CALLBACK_ID => bobber::SPEC,
        _ => return None,
    };
    let (reads, writes) = spec.access(input.hook)?;
    if input.read_mask != reads
        || input.state_len != spec.state_len
        || input.field_count as usize != spec.field_count
        || input.reserved != 0
        || !input.dt.is_finite()
        || input.dt < 0.0
        || input.fields[..spec.field_count]
            .iter()
            .any(|value| !value.is_finite())
        || (reads & LOCAL_YXZ_DEGREES != 0 && !finite(input.local_yxz_degrees))
        || (reads & WORLD_POSITION != 0 && !finite(input.world_position))
    {
        return None;
    }
    let mut output = BehaviorOutputV1 {
        struct_size: size_of::<BehaviorOutputV1>() as u32,
        write_mask: writes,
        state_len: spec.state_len,
        ..Default::default()
    };
    let state_len = spec.state_len as usize;
    output.state[..state_len].copy_from_slice(&input.state[..state_len]);

    // 每个分支校验自己实际消费的变换，防止修改描述后读取未申请的输入。
    match (input.callback_id, input.hook, reads, writes) {
        (spinner::CALLBACK_ID, HOOK_UPDATE, LOCAL_YXZ_DEGREES, LOCAL_YXZ_DEGREES) => {
            let [x, y, z] = input.local_yxz_degrees;
            output.local_yxz_degrees = [x, y + input.fields[spinner::FIELD_SPEED] * input.dt, z];
        }
        (bobber::CALLBACK_ID, HOOK_START, WORLD_POSITION, 0) => {
            // 宿主为每次挂载先调用 start。状态尾部按 ABI 继续清零。
            write_state(&mut output.state, input.world_position[1], 0.0);
            write_log(&mut output, START_LOG);
        }
        (bobber::CALLBACK_ID, HOOK_UPDATE, WORLD_POSITION, WORLD_POSITION) => {
            let base_y = f32::from_le_bytes(input.state[..STATE_WORD].try_into().ok()?);
            let elapsed =
                f32::from_le_bytes(input.state[STATE_WORD..STATE_LEN].try_into().ok()?) + input.dt;
            let [x, _, z] = input.world_position;
            let phase = elapsed * input.fields[bobber::FIELD_HZ] * std::f32::consts::TAU;
            if !base_y.is_finite() || !phase.is_finite() {
                return None;
            }
            let y = base_y + phase.sin() * input.fields[bobber::FIELD_AMPLITUDE];
            output.world_position = [x, y, z];
            write_state(&mut output.state, base_y, elapsed);
        }
        (bobber::CALLBACK_ID, HOOK_DESTROY, 0, 0) => write_log(&mut output, DESTROY_LOG),
        _ => return None,
    }
    if !finite(output.local_yxz_degrees) || !finite(output.world_position) {
        return None;
    }
    Some(output)
}

fn finite(vector: [f32; 3]) -> bool {
    vector.into_iter().all(f32::is_finite)
}

fn write_state(state: &mut [u8; MAX_STATE_BYTES], base_y: f32, elapsed: f32) {
    state[..STATE_WORD].copy_from_slice(&base_y.to_le_bytes());
    state[STATE_WORD..STATE_LEN].copy_from_slice(&elapsed.to_le_bytes());
}

fn write_log(output: &mut BehaviorOutputV1, log: &str) {
    output.log[..log.len()].copy_from_slice(log.as_bytes());
    output.log_len = log.len() as u32;
}
