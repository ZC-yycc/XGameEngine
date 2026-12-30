//! 原生行为插件 V1 的固定缓冲 ABI。信任验证和动态库调用由宿主负责。

use std::mem::size_of;

pub const DESCRIPTOR_SYMBOL: &[u8] = b"xgc_plugin_descriptor_v1\0";
pub const ABI_VERSION: u32 = 1;
pub const OK: u32 = 0;
pub const CAP_BEHAVIORS: u32 = 1;
pub const MAX_FIELDS: usize = 16;
pub const MAX_STATE_BYTES: usize = 64;
pub const MAX_LOG_BYTES: usize = 256;

pub const HOOK_START: u32 = 1;
pub const HOOK_UPDATE: u32 = 2;
pub const HOOK_DESTROY: u32 = 3;
/// 只读标量方法。输入 fields 是作者字段后接参数，输出 state 的前 4 字节为小端 f32。
/// 此入口不共享实例状态、日志及变换读写权。方法编号与钩子编号分开解释。
pub const HOOK_METHOD: u32 = 4;

pub const LOCAL_YXZ_DEGREES: u32 = 1;
pub const WORLD_POSITION: u32 = 2;
pub const KNOWN_TRANSFORMS: u32 = LOCAL_YXZ_DEGREES | WORLD_POSITION;

/// `struct_size` 的单位为字节，`reserved` 在 V1 必须为零。
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct DescriptorHeaderV1 {
    pub struct_size: u32,
    pub abi_version: u32,
    pub capabilities: u32,
    pub reserved: u32,
}

/// 宿主先零初始化并保有这块存储。摘要为描述文件原始 UTF-8 的 SHA-256。
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct PluginDescriptorV1 {
    pub header: DescriptorHeaderV1,
    pub metadata_sha256: [u8; 32],
    pub behavior: Option<BehaviorFn>,
}

/// 两个指针均为调用期借用。插件仅写 `out` 的 `capacity` 字节及 `written`。
/// V1 返回成功时必须刚好写出完整表，函数地址须为空或为本 ABI 的函数。
pub type DescriptorFn =
    unsafe extern "C" fn(out: *mut PluginDescriptorV1, capacity: u32, written: *mut u32) -> u32;

/// `fields` 按元数据字段顺序；未声明的输入、保留区与状态尾部清零。
/// `local_yxz_degrees` 的分量顺序为 X/Y/Z，角度的合成顺序为 YXZ。
#[repr(C)]
pub struct BehaviorInputV1 {
    pub struct_size: u32,
    pub callback_id: u32,
    pub hook: u32,
    pub read_mask: u32,
    pub entity_id: u64,
    pub dt: f32,
    pub field_count: u32,
    pub state_len: u32,
    pub reserved: u32,
    pub fields: [f32; MAX_FIELDS],
    pub state: [u8; MAX_STATE_BYTES],
    pub local_yxz_degrees: [f32; 3],
    pub world_position: [f32; 3],
}

/// `state_len` 必须等于实例在描述文件里的状态长度；日志为 UTF-8，可为空。
#[repr(C)]
pub struct BehaviorOutputV1 {
    pub struct_size: u32,
    pub write_mask: u32,
    pub state_len: u32,
    pub log_len: u32,
    pub local_yxz_degrees: [f32; 3],
    pub world_position: [f32; 3],
    pub state: [u8; MAX_STATE_BYTES],
    pub log: [u8; MAX_LOG_BYTES],
}

impl Default for BehaviorOutputV1 {
    fn default() -> Self {
        Self {
            struct_size: 0,
            write_mask: 0,
            state_len: 0,
            log_len: 0,
            local_yxz_degrees: [0.0; 3],
            world_position: [0.0; 3],
            state: [0; MAX_STATE_BYTES],
            log: [0; MAX_LOG_BYTES],
        }
    }
}

/// 宿主保有所有缓冲。成功返回后先检查完整输出，再提交状态和变换。
/// 插件不能保留参数指针、越界写入或让 panic 穿过该入口。
pub type BehaviorFn = unsafe extern "C" fn(
    input: *const BehaviorInputV1,
    out: *mut BehaviorOutputV1,
    capacity: u32,
    written: *mut u32,
) -> u32;

#[derive(Debug, PartialEq, Eq)]
pub enum AbiError {
    CallbackStatus(u32),
    ShortHeader,
    DescriptorSize,
    Version,
    Capabilities,
    Reserved,
    MetadataDigest,
    MissingBehavior,
    OutputSize,
    WriteMask,
    StateLength,
    LogLength,
    LogEncoding,
    NonfiniteTransform,
}

/// 接收由宿主分配、初始化并完整持有的输出，绝不从插件返回的地址读取结构。
pub fn validate_descriptor(
    descriptor: &PluginDescriptorV1,
    status: u32,
    written: u32,
    metadata_sha256: &[u8; 32],
) -> Result<BehaviorFn, AbiError> {
    if status != OK {
        return Err(AbiError::CallbackStatus(status));
    }
    if written < size_of::<DescriptorHeaderV1>() as u32 {
        return Err(AbiError::ShortHeader);
    }
    let expected = size_of::<PluginDescriptorV1>() as u32;
    if written != expected || descriptor.header.struct_size != expected {
        return Err(AbiError::DescriptorSize);
    }
    if descriptor.header.abi_version != ABI_VERSION {
        return Err(AbiError::Version);
    }
    if descriptor.header.capabilities != CAP_BEHAVIORS {
        return Err(AbiError::Capabilities);
    }
    if descriptor.header.reserved != 0 {
        return Err(AbiError::Reserved);
    }
    if &descriptor.metadata_sha256 != metadata_sha256 {
        return Err(AbiError::MetadataDigest);
    }
    descriptor.behavior.ok_or(AbiError::MissingBehavior)
}

pub fn validate_behavior_output(
    output: &BehaviorOutputV1,
    status: u32,
    written: u32,
    allowed_writes: u32,
    expected_state_len: u32,
) -> Result<&str, AbiError> {
    if status != OK {
        return Err(AbiError::CallbackStatus(status));
    }
    let expected = size_of::<BehaviorOutputV1>() as u32;
    if written != expected || output.struct_size != expected {
        return Err(AbiError::OutputSize);
    }
    if output.write_mask & !(KNOWN_TRANSFORMS & allowed_writes) != 0 {
        return Err(AbiError::WriteMask);
    }
    if output.state_len != expected_state_len || output.state_len as usize > MAX_STATE_BYTES {
        return Err(AbiError::StateLength);
    }
    if (output.write_mask & LOCAL_YXZ_DEGREES != 0
        && output
            .local_yxz_degrees
            .iter()
            .any(|value| !value.is_finite()))
        || (output.write_mask & WORLD_POSITION != 0
            && output.world_position.iter().any(|value| !value.is_finite()))
    {
        return Err(AbiError::NonfiniteTransform);
    }
    let log = output
        .log
        .get(..output.log_len as usize)
        .ok_or(AbiError::LogLength)?;
    std::str::from_utf8(log).map_err(|_| AbiError::LogEncoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_layout_contract() {
        assert_eq!(size_of::<DescriptorHeaderV1>(), 16);
        assert_eq!(
            std::mem::offset_of!(PluginDescriptorV1, metadata_sha256),
            16
        );
        assert_eq!(std::mem::offset_of!(PluginDescriptorV1, behavior), 48);
        assert_eq!(
            size_of::<PluginDescriptorV1>(),
            48 + size_of::<BehaviorFn>()
        );
        assert_eq!(std::mem::offset_of!(BehaviorInputV1, entity_id), 16);
        assert_eq!(std::mem::offset_of!(BehaviorInputV1, fields), 40);
        assert_eq!(size_of::<BehaviorInputV1>(), 192);
        assert_eq!(std::mem::offset_of!(BehaviorOutputV1, state), 40);
        assert_eq!(size_of::<BehaviorOutputV1>(), 360);
    }

    #[test]
    fn rejected_descriptor_never_provides_callable_address() {
        let full = size_of::<PluginDescriptorV1>() as u32;
        let mut descriptor = PluginDescriptorV1 {
            header: DescriptorHeaderV1 {
                struct_size: full,
                abi_version: ABI_VERSION,
                capabilities: CAP_BEHAVIORS,
                reserved: 0,
            },
            ..Default::default()
        };
        let digest = [0; 32];
        for written in [0, 15] {
            assert_eq!(
                validate_descriptor(&descriptor, OK, written, &digest).err(),
                Some(AbiError::ShortHeader)
            );
        }
        for written in [full - 1, full + 1, u32::MAX] {
            assert_eq!(
                validate_descriptor(&descriptor, OK, written, &digest).err(),
                Some(AbiError::DescriptorSize)
            );
        }
        descriptor.header.abi_version = ABI_VERSION + 1;
        assert_eq!(
            validate_descriptor(&descriptor, OK, full, &digest).err(),
            Some(AbiError::Version)
        );
        descriptor.header.abi_version = ABI_VERSION;
        descriptor.header.capabilities |= 1 << 31;
        assert_eq!(
            validate_descriptor(&descriptor, OK, full, &digest).err(),
            Some(AbiError::Capabilities)
        );
        descriptor.header.capabilities = CAP_BEHAVIORS;
        descriptor.header.reserved = 1;
        assert_eq!(
            validate_descriptor(&descriptor, OK, full, &digest).err(),
            Some(AbiError::Reserved)
        );
        descriptor.header.reserved = 0;
        assert_eq!(
            validate_descriptor(&descriptor, OK, full, &[1; 32]).err(),
            Some(AbiError::MetadataDigest)
        );
        assert_eq!(
            validate_descriptor(&descriptor, OK, full, &digest).err(),
            Some(AbiError::MissingBehavior)
        );
    }

    #[test]
    fn malformed_behavior_output_is_rejected_before_use() {
        let full = size_of::<BehaviorOutputV1>() as u32;
        let mut output = BehaviorOutputV1 {
            struct_size: full,
            write_mask: WORLD_POSITION,
            state_len: 8,
            ..Default::default()
        };
        assert_eq!(
            validate_behavior_output(&output, OK, full, WORLD_POSITION, 8),
            Ok("")
        );
        assert_eq!(
            validate_behavior_output(&output, OK, full - 1, WORLD_POSITION, 8),
            Err(AbiError::OutputSize)
        );
        assert_eq!(
            validate_behavior_output(&output, OK, full, 0, 8),
            Err(AbiError::WriteMask)
        );
        assert_eq!(
            validate_behavior_output(&output, OK, full, WORLD_POSITION, 7),
            Err(AbiError::StateLength)
        );
        output.log_len = u32::MAX;
        assert_eq!(
            validate_behavior_output(&output, OK, full, WORLD_POSITION, 8),
            Err(AbiError::LogLength)
        );
        output.log_len = 1;
        output.log[0] = 0xff;
        assert_eq!(
            validate_behavior_output(&output, OK, full, WORLD_POSITION, 8),
            Err(AbiError::LogEncoding)
        );
        output.log_len = 0;
        output.world_position[0] = f32::NAN;
        assert_eq!(
            validate_behavior_output(&output, OK, full, WORLD_POSITION, 8),
            Err(AbiError::NonfiniteTransform)
        );
    }
}
