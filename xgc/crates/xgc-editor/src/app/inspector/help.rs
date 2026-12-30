//! 只翻译编辑器内置的字段提示，保留反射接口和作者插件的说明原文。
//! 事件和剪辑都有 time，嵌套字段名也会重复。用原说明匹配，避免错误解释同名字段。
use super::FieldSchema;

pub(super) fn prepare(field: &mut FieldSchema) {
    if let Some(text) = translated(&field.doc) {
        field.doc = text.into();
    }
    for child in field
        .fields
        .iter_mut()
        .chain(&mut field.variants)
        .chain(field.element.as_deref_mut())
    {
        prepare(child);
    }
}

fn translated(doc: &str) -> Option<&'static str> {
    Some(match doc {
        "相对父节点的平移" => "Position relative to the parent",
        "单位四元数" => "Rotation as a unit quaternion",
        "逐轴缩放" => "Scale along each local axis",
        "世界空间线速度" => "Linear velocity in world space",
        "显示名" => "Display name",
        "父实体 ID" => "Parent entity ID",
        "世界空间平移" => "Position in world space",
        "世界空间单位四元数" => "World rotation as a unit quaternion",
        "世界空间逐轴缩放" => "Scale along each world axis",
        "项目碰撞矩阵中的层索引" => "Layer index in the project collision matrix",
        "模型路径 / builtin URI" => "Model path or built-in URI",
        "线性基色 RGBA 乘子" => "Base color multiplier in linear RGBA",
        "金属度覆盖值 0..1；写字段会同时置 metallic_override" => {
            "Metallic value from 0 to 1. Editing it enables the override."
        }
        "是否用 metallic 覆盖模型 / 资产金属度" => {
            "Use this metallic value instead of the model or material value"
        }
        "粗糙度覆盖值 0..1；写字段会同时置 roughness_override" => {
            "Roughness from 0 to 1. Editing it enables the override."
        }
        "是否用 roughness 覆盖模型 / 资产粗糙度" => {
            "Use this roughness instead of the model or material value"
        }
        "材质资产引用（guid:// 或项目相对路径；空 = 不用）" => {
            "Material GUID or project-relative path. Leave blank to use the model material."
        }
        "垂直视场角" => "Vertical field of view",
        "近裁剪面" => "Near clipping plane",
        "远裁剪面" => "Far clipping plane",
        "是否作为主相机" => "Use as the main camera",
        "按从近到远排列，空列表表示未配置 LOD" => {
            "Levels from nearest to farthest. Leave empty to disable LOD."
        }
        "内建图元、模型 GUID 或项目相对路径" => {
            "Built-in primitive, model GUID or project-relative path"
        }
        "此级的最大距离，零或负值表示无限距离" => {
            "Maximum distance for this level. Zero or less means unlimited."
        }
        "每个形变目标一个权重，越界值由渲染侧钳到 0..1" => {
            "One weight per morph target. Rendering clamps each weight to the range 0 to 1."
        }
        "Lua 脚本的项目相对路径或 GUID，空列表表示无挂载" => {
            "Lua scripts by project-relative path or GUID. An empty list has no scripts attached."
        }
        "音频路径" => "Audio clip path",
        "线性音量 0..1" => "Linear volume from 0 to 1",
        "播放速率 / 音高" => "Playback speed and pitch",
        "是否循环" => "Loop playback",
        "进场景自动播放" => "Play when the scene opens",
        "是否 3D 空间化" => "Enable 3D spatial audio",
        "总线：master / sfx / bgm / voice" => "Output bus (master, sfx, bgm or voice)",
        "cuboid 半边长" => "Half the box dimensions",
        "ball / capsule / cylinder 半径" => "Radius of the ball, capsule or cylinder",
        "capsule / cylinder 半高" => "Half the height of the capsule or cylinder",
        "库仑摩擦" => "Coulomb friction coefficient",
        "弹性 0..1" => "Restitution from 0 to 1",
        "质量；0 = 按密度推算" => "Mass. Set to zero to derive it from density.",
        "重力缩放" => "Gravity multiplier",
        "传感器 / 触发器" => "Use as a trigger",
        "总高度（米）" => "Total height in meters",
        "胶囊半径（米）" => "Capsule radius in meters",
        "自动上台阶最大高度（米）" => "Maximum automatic step height in meters",
        "可站立最大坡度（度）" => "Steepest walkable slope in degrees",
        "与障碍物保持的皮肤宽度（米）" => "Clearance from obstacles in meters",
        "贴地吸附距离（米）" => "Ground snap distance in meters",
        "起跳竖直速度（米/秒）" => "Vertical jump speed in meters per second",
        "起跳请求；系统消费后清零" => {
            "Request a jump. The controller clears the request after processing it."
        }
        "运行时是否踩地" => "Touching the ground at runtime",
        "X / Z 方向覆盖范围" => "Footprint along X and Z",
        "X 方向总抬升" => "Total rise along X",
        "glTF 动画剪辑名；空 = 绑定姿势" => {
            "glTF clip name. Leave blank for the bind pose."
        }
        "独立 .anim.ron 资产，按局部变换关键帧驱动实体" => {
            "Local transform keys from a separate .anim.ron file. Use Animation to record a clip."
        }
        "剪辑的动画事件表" => "Events shared by all clips on this Animator",
        "从剪辑开始计算的触发时刻" => "Event time from the start of the clip",
        "传给 on_anim_event 的事件名；空名不派发" => {
            "Event name sent to on_anim_event. Blank names are skipped."
        }
        "播放速度倍率" => "Playback speed multiplier",
        "是否自动开始" => "Start playback automatically",
        "切剪辑淡入时长（秒）" => "Fade duration in seconds when changing clips",
        "剪辑时长（秒）；0 = 未知，不循环截断" => {
            "Clip duration in seconds. Zero means unknown and disables time wrapping."
        }
        "当前播放时间（秒）" => "Current playback time in seconds",
        "动画位移的基准位置；采样结果 = base + 关键帧偏移" => {
            "Add the sampled position offset to this position"
        }
        "动画旋转的基准四元数；采样结果 = base * 关键帧旋转" => {
            "Multiply this quaternion by the sampled rotation"
        }
        "动画缩放的基准；采样结果 = base * 关键帧缩放" => {
            "Multiply this scale by the sampled scale"
        }
        "转场来源剪辑；空 = 无转场" => {
            "Outgoing clip. Blank when no transition is active."
        }
        "转场已进行时间" => "Elapsed transition time",
        "转场总时长；0 = 硬切" => "Total transition duration. Zero means an instant cut.",
        "转场来源剪辑的播放时间，按旧剪辑自己的时钟推进" => {
            "Playback time on the outgoing clip's own clock"
        }
        "转场来源剪辑的播放速度（切换时刻定格）" => {
            "Outgoing playback speed at the start of the transition"
        }
        "转场来源剪辑是否循环（切换时刻定格）" => {
            "Loop setting on the outgoing clip at the start of the transition"
        }
        "叠加层剪辑名；增量 = 当前帧 − 该剪辑第 0 帧参考姿势" => {
            "Additive clip relative to its first frame"
        }
        "叠加层权重 ∈ [0,1]；0 = 不叠加" => {
            "Additive weight from 0 to 1. Zero disables the layer."
        }
        "叠加层播放速度倍率（独立时钟）" => {
            "Playback speed on the additive layer's clock"
        }
        "叠加层是否循环" => "Loop the additive layer",
        "叠加层播放时间（秒），由 AnimatorSystem 推进" => {
            "Additive layer playback time in seconds"
        }
        "根运动配置 RON（node + axes）；空 = 不做根运动" => {
            "Root motion settings in RON (node and axes). Leave blank to disable root motion."
        }
        "空机器不驱动 Animator" => "An empty state machine leaves the Animator unchanged",
        "入口状态名" => "Entry state name",
        "机器可播放的状态" => "States this machine can play",
        "状态名" => "State name",
        "模型上的剪辑名" => "Clip name on the model",
        "播放速度倍数" => "Playback speed multiplier",
        "按优先级排列的转移" => "Transitions in priority order",
        "任意状态或指定来源状态" => "Any state or a specific source state",
        "目标状态名" => "Destination state name",
        "无条件，或与参数阈值比较" => {
            "Always transition or compare a parameter with a threshold"
        }
        "淡入时长；非正值使用 Animator 的设置" => {
            "Fade duration. Zero or less uses the Animator setting."
        }
        "当前状态名；空表示从机器入口开始" => {
            "Current state name. Leave blank to start at the entry state."
        }
        "当前状态已持续时间" => "Elapsed time in this state",
        "按名字保存的状态机参数；条件中未设定的参数按零处理" => {
            "Named parameters. Conditions read missing parameters as zero."
        }
        "栈内顺序即混合顺序" => "Layers blend in stack order",
        "脚本按名选择第一层" => "Scripts select the first layer with this name",
        "层机器启用时由当前状态选择剪辑" => {
            "The active state selects the clip when the layer uses a state machine"
        }
        "混合时钳制到 [0, 1]" => "Blending clamps the weight to the range 0 to 1",
        "骨骼子树根名单；空名单覆盖全身" => {
            "Bone subtree roots. An empty mask includes the entire skeleton."
        }
        "Tab 导航顺序。正数优先，0 自动，重号按持久编号排列。" => {
            "Tab visits positive indices first, then zero (automatic). Ties follow the object ID."
        }
        "是否把后代裁剪到本元素矩形" => "Clip descendants to this element",
        "stretch / preserve（保持宽高比）/ cover（裁剪填满）/ nine_slice" => {
            "Stretch, preserve aspect ratio, crop to cover or use nine-slice scaling"
        }
        "九宫格边宽（源图像素）；0 = 关闭" => {
            "Border width in source pixels. Zero disables nine-slice scaling."
        }
        "图片着色乘子（线性 RGBA）；白 = 原图" => {
            "Image tint in linear RGBA. White preserves the source colors."
        }
        "填充比例 0..=1：从左往右裁剪（与九宫格互斥）" => {
            "Fill from left to right (0 to 1). Cannot be combined with nine-slice scaling."
        }
        "x / y / width / height（像素）" => "X, Y, width and height in pixels",
        "生效裁剪矩形" => "Effective clipping rectangle",
        "以固定步为单位的过场轨道" => {
            "Camera, particle and event keys in fixed steps. Edit in Window > Timeline."
        }
        "完整粒子配置的 RON 快照" => "Full particle settings in RON",
        "来源预制体路径或 GUID" => "Source prefab path or GUID",
        "预制体内的源实体 ID" => "Entity ID in the source prefab",
        "是否为预制体实例根" => "Root of this prefab instance",
        _ => return None,
    })
}

#[test]
fn inspector_mixed_builtin_field_help_covers_nested_fields() {
    fn check(field: &FieldSchema) {
        assert!(field.doc.is_ascii(), "{}  {}", field.name, field.doc);
        for nested in field
            .fields
            .iter()
            .chain(&field.variants)
            .chain(field.element.as_deref())
        {
            check(nested);
        }
    }
    for mut schema in xgc_world::builtin_registry().schema().types {
        for field in &mut schema.fields {
            prepare(field);
            check(field);
        }
    }
}
