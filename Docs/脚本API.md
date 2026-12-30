# 脚本 API 参考

> **体裁为 Lua 脚本参考。** 本文保留 191 个函数与 8 个钩子的调用示例。当前注册与行为见 [XGC 脚本实现](../xgc/crates/xgc-script/src)及[绑定回归](../xgc/crates/xgc-script/tests)。脚本放在项目的 `Scripts/` 目录，实体用项目相对路径或 `guid://` 引用 `.lua` 文件。

快速定位 · [生命周期](#二生命周期钩子) · [实体](#42-其它实体) · [物理](#44-物理) · [输入](#45-输入) · [动画](#49-动画剪辑切换状态机与叠加层) · [音频](#412-音频) · [游戏 UI](#415-游戏-ui) · [切场](#417-场景切换) · [存档](#418-存档与变量savegame)

维护脚本绑定时先查[脚本与界面源码索引](../xgc/docs/modules/脚本与界面.md)。[绑定测试](../xgc/crates/xgc-script/src/api.rs)从本页表格首列提取函数签名。

---

## 一、最小示例

```lua
-- Scripts/Spinner.lua
local SPIN_SPEED = 75.0   -- 度 / 秒

function update(ctx)
    local r = rot(ctx)
    set_rot(ctx, r.x, r.y + SPIN_SPEED * delta(ctx), r.z)
end
```

在实体的 [`script.lua` 组件](../xgc/crates/xgc-world/src/gameplay_components.rs)中，把 `Scripts/Spinner.lua` 或它的 GUID 加到 `paths` 列表。运行时按列表顺序派发同一阶段的钩子。[XGame 展示场景](../projects/XGame/scenes/showcase.json)中的 Spinner 使用[脚本元数据](../projects/XGame/Scripts/Spinner.lua.meta)记录的 GUID。

---

### 按名称调用组件方法

挂载脚本和持有世界的独立 Lua 宿主都提供 `xgc.invoke(id, component, method, ...)`。这里的 `id` 是目标实体的持久编号。用 `xgc.methods(id, component)` 获取当前目标对脚本开放的方法列表，每项含 `name`、`summary`、`mutable`、`parameters` 和可选的 `returns`。参数按 [组件方法签名](../xgc/docs/modules/世界与反射.md#组件方法) 排列。无返回值时得到 `nil`。传错参数、目标缺失、方法未向脚本开放都会抛出 Lua 错误，可用 `pcall` 捕获。

```lua
function start(ctx)
    local id = self_id(ctx)
    xgc.invoke(id, "core.transform", "translate", {x=1, y=0, z=0})
    local p = xgc.invoke(id, "core.transform", "local_position")
    log(ctx, tostring(p.x))
end
```

挂载模式读取本步快照，连续调用可读回暂存字段，写入随命令队列结算。新挂载组件从下一次快照开始可用。独立宿主直接向所持世界提交命令。批脚本仍使用批视图。

## 二、生命周期钩子

八个钩子，**全部可选**（没定义就不调用，不需要写空函数）。

| 钩子 | 时机 | 典型用途 |
|---|---|---|
| `function start(ctx)` | 实体进入运行时后**一次** | 初始化状态、找别的实体 |
| `function update(ctx)` | 游戏未暂停时每步一次，脚本时钟暂停时仍调用 | 视觉、UI、非物理逻辑 |
| `function paused_update(ctx)` | 仅游戏暂停时每步一次 | 菜单交互和恢复游戏 |
| `function fixed_update(ctx)` | **每个未暂停的模拟步**一次，在 `update` 之后 | 与物理交互的逻辑 |
| `function on_collision_enter(ctx, other)` | 与另一个实体**开始**接触时一次 | 拾取、伤害、触发器 |
| `function on_collision_exit(ctx, other)` | **结束**接触时一次 | 离开触发区、停止持续伤害 |
| `function on_anim_event(ctx, name)` | 基础通道剪辑跨过事件时刻时一次 | 脚步声、打击判定、特效挂点 |
| `function on_destroy(ctx)` | 运行时移除脚本挂载时调用 | 清理、生成特效 |

`name` 是**动画事件名**（`animation.animator` 组件的 `events` 表中登记的字符串）。时间按**基础通道当前剪辑**的本地时间轴解释：换剪辑 / 换状态时归零重新计时；
循环剪辑每圈到点各来一次，一帧跨多个事件时按时间轴顺序派发。分层与叠加层不触发。
静帧（`autoplay = false`）不派发；速度为 0 的剪辑在**起步那一帧**仍会派发
`time = 0` 的事件。

`other` 是**对方的实体 id**（整数，与 `self_id(ctx)` / `entity_id(ctx, name)` 同一种值）。
碰撞事件**双方各收一次**（Unity 的 `OnCollisionEnter` 同款语义），持续接触
不会每帧刷。对瞬时的"穿过就触发"，在 `on_collision_enter` 里判断
`entity_name(ctx, other)` 即可。

> [宿主](../xgc/crates/xgc-host/src/lib.rs)按固定步运行脚本。`update` 和 `fixed_update` 拿到相同的 `delta(ctx)`，即固定步长乘以本步开始时的脚本时间倍率。渲染帧和模拟步的次数可以不同。

---

## 三、两个必须知道的语义

### 1. 顶层 `local` 的作用域

```lua
local speed = 5.0
```

钩子通过 Lua 闭包访问顶层变量。脚本重载时会重新执行顶层代码，因此建议把常量、辅助函数放在顶层，按实体保存的可变状态交给 `state_*`。

### 2. 想存"每实体的状态"用 `state_*`，别用顶层变量

计时器 / 冷却 / 血量这类**每实体**可变状态必须走这组 API：

```lua
function update(ctx)
    -- 冷却：每 0.5 秒才能开一枪
    local cd = state_get_or(ctx, "cooldown", 0.0) - delta(ctx)
    state_set(ctx, "cooldown", cd)

    if cd <= 0.0 and action_pressed(ctx, "Fire") then
        log(ctx, "bang!")
        state_set(ctx, "cooldown", 0.5)
    end
end
```

`state_*` 存的东西按 **`(实体, 脚本)` 分开** —— 同一个脚本挂在 10 个实体上，
每个实体有自己独立的一份状态。

---

## 四、API 一览

所有函数都把 `ctx` 作为**第一个参数**。

### 4.1 自身变换

| 函数 | 说明 |
|---|---|
| `pos(ctx)` | 自身**世界**坐标 → `{x, y, z}` 表 |
| `set_pos(ctx, x, y, z)` | 设置**世界**坐标（有父节点时自动换算回局部） |
| `local_pos(ctx)` / `set_local_pos(ctx, x, y, z)` | **局部**坐标 |
| `translate(ctx, dx, dy, dz)` | 世界空间平移增量 |
| `rot(ctx)` | 自身**局部**欧拉角（度），顺序 Y-X-Z → `{x, y, z}` 表 |
| `set_rot(ctx, x, y, z)` | 设置局部欧拉角（度，顺序同 `rot`：Y-X-Z） |
| `rotate(ctx, dx, dy, dz)` | 叠加旋转增量（度） |
| `scale(ctx)` / `set_scale(ctx, x, y, z)` | 局部缩放 |
| `forward(ctx)` / `right(ctx)` / `up(ctx)` | 世界空间的朝向向量 |
| `self_id(ctx)` / `self_name(ctx)` | 自身标识 |

> **位置用世界、旋转用局部**：位置几乎总在"摆到哪里"的语境里（父节点已经摆好了），
> 旋转几乎总在"这个物体自己转多少"的语境里。

### 4.2 其它实体

| 函数 | 说明 |
|---|---|
| `entity_count(ctx)` | 场景实体数 |
| `entity_at(ctx, index)` | 索引 → 实体 ID |
| `entity_id(ctx, name)` | 名字 → 实体 ID（找不到返回 `0`） |
| `entity_name(ctx, id)` / `entity_model(ctx, id)` | 查询 |
| `set_entity_model(ctx, id, path)` | 换模型（`"builtin://cube"` 或项目相对路径） |
| `entity_pos(ctx, id)` / `set_entity_pos(ctx, id, x, y, z)` | 世界坐标 |
| `entity_rot(ctx, id)` / `set_entity_rot(ctx, id, x, y, z)` | 局部欧拉角（度） |
| `entity_forward(ctx, id)` | 该实体世界朝向的 +Z（绕到背后 / 判断"它背没背对我"） |
| `entity_scale(ctx, id)` / `set_entity_scale(ctx, id, x, y, z)` | 局部缩放 |
| `distance_to(ctx, id)` | 与目标的距离 |
| `set_parent(ctx, child, parent)` | 重挂父节点（`parent = 0` 表示回到根） |
| `destroy(ctx, id)` | 销毁实体**及其整棵子树** |

### 4.3 生成实体

| 函数 | 说明 |
|---|---|
| `spawn_entity(ctx, name, model)` | 生成一个纯视觉实体，返回它的 ID |
| `spawn_entity_at(ctx, name, model, x, y, z)` | 同上，指定位置 |
| `spawn_ball(ctx, name, radius, x, y, z)` | 生成一个动态球（带刚体与球碰撞体） |
| `spawn_static_box(ctx, name, hx, hy, hz, x, y, z)` | 生成一个静态盒子 |
| `spawn_prefab(ctx, path, x, y, z)` | **实例化一个预制体资产**，返回实例根 ID（失败返回 `nil`） |
| `spawn_prefab_under(ctx, path, parent, x, y, z)` | 同上，但把实例根挂到 `parent` 底下，坐标为**局部** |

> 返回的 ID **立刻可用** —— `local id = spawn_entity(...)` 之后马上
> `set_entity_pos(ctx, id, ...)` 是生效的。

> 函数名带 `_entity` 后缀是历史命名（早期脚本语言把 `spawn` 保留成了关键字），
> 现在保持不变以免破坏既有脚本。

```lua
-- 敌人 / 子弹 / 掉落物：预制体里有什么就生成什么（层级 / 变换 / 物理 /
-- 粒子 / 音频 / 相机 / UI 全带上），子节点相对位置原样保留。
local e = spawn_prefab(ctx, "Prefabs/Pillar.prefab.json", 0.0, 1.0, 0.0)
if e ~= nil then
    set_entity_pos(ctx, e, 4.0, 1.0, 0.0)      -- 立刻可用
else
    log(ctx, "生成失败：预制体读不到（见 error 日志）")
end

-- 挂在玩家手上的子弹：跟着玩家走，不用每帧自己追。
spawn_prefab_under(ctx, "Prefabs/Pillar.prefab.json", self_id(ctx), 0.0, 1.5, 0.0)
```

- **位置语义**：`spawn_prefab` 的坐标**覆盖**根的**世界**位置（Unity
  `Instantiate(prefab, pos, rot)` 同款）；`spawn_prefab_under` 的坐标是**局部**
  偏移。两者都不会叠加到预制体自己写的位置上。
- 缺少资产装载器、预制体 JSON 无法读取或解析、没有可实例化实体时返回 `nil`，错误原因写入日志。示例使用 [XGame 预制体](../projects/XGame/Prefabs/Pillar.prefab.json)。

### 4.4 物理

| 函数 | 说明 |
|---|---|
| `has_physics(ctx, id)` | 这个实体有没有刚体 |
| `raycast(ctx, ox, oy, oz, dx, dy, dz, max_dist)` | 射线检测，返回一个表 |
| `raycast_masked(ctx, ox, oy, oz, dx, dy, dz, max_dist, layer_mask)` | 只命中 `layer_mask` 里那些层（第 N 位 = 第 N 层）；**不看碰撞矩阵** |
| `set_layer(ctx, id, layer)` | 更新实体碰撞层（0–31，越界取模），返回是否成功 |
| `layer(ctx, id)` | 实体所在的层；实体不存在返回 `nil` |
| `apply_force(ctx, id, x, y, z)` | 施力（持续，下一帧清零） |
| `apply_impulse(ctx, id, x, y, z)` | 施冲量（瞬间改速度） |
| `add_torque(ctx, id, x, y, z)` | 施加力矩 |
| `velocity(ctx, id)` / `set_velocity(ctx, id, x, y, z)` | 线速度 |
| `gravity(ctx)` / `set_gravity(ctx, x, y, z)` | 全局重力 |

`raycast` 返回的表字段：`hit`(bool)、`point`(`{x,y,z}`)、`normal`(`{x,y,z}`)、
`distance`(float)、`entity`(整数，0 表示没打中实体)、`is_sensor`(bool)。
**永远有全部字段**（没打中时 `hit = false`、其余为零值），所以脚本不必先判空。

```lua
function update(ctx)
    -- 脚下 0.6 米内有没有地？
    local p = pos(ctx)
    local r = raycast(ctx, p.x, p.y, p.z, 0.0, -1.0, 0.0, 0.6)
    if not r.hit then
        log(ctx, "踩空了")
    end
end
```

> `raycast` 会自动忽略**传感器**，并排除自身刚体（避免从自己内部出发打到自己）。

**层掩码**（`raycast_masked`）只筛"目标在哪一层"，与碰撞矩阵无关：摄像机射线
只打几何体层时，即便几何体层和摄像机层被设成互不碰撞，射线照样打得中 —— 矩阵
管接触，查询掩码管"我想看什么"。掩码是 32 位整数，第 N 位为 1 表示"包含第 N 层"：

```lua
-- 只看第 1、3 层（0b1010）
local r = raycast_masked(ctx, p.x, p.y, p.z, 0.0, -1.0, 0.0, 5.0, 0xA)
```

`set_layer` 将碰撞层组件的变更加入命令队列。若同一步已经排队添加该组件，再次设置只改初值，避免重复添加。实体不存在时返回 `false`。

### 4.4.1 角色控制器

挂载 `physics.character` 组件后，用下列函数驱动角色控制器。

| 函数 | 说明 |
|---|---|
| `character_simple_move(ctx, vx, vy, vz)` | **最常用**：给水平速度（米/秒），重力、坡面跟随、陡坡滑落由引擎负责 |
| `character_move(ctx, dx, dy, dz)` | 按**位移**移动（米），不施加重力；竖直速度自己管 |
| `character_jump(ctx, speed)` | 着地时起跳（米/秒），返回是否成功；空中调用返回 `false`（无二段跳） |
| `character_velocity(ctx)` | 角色当前速度 → `{x, y, z}`（**实际**速度：撞墙后水平分量归零） |
| `character_set_velocity(ctx, x, y, z)` | 直接改速度（击退 / 传送带） |
| `character_is_grounded(ctx)` | 是否着地 |
| `character_ground_normal(ctx)` | 脚下法线 → `{x, y, z}`（腾空时是 `{0,1,0}`） |
| `character_is_sliding(ctx)` | 是否正在陡坡上自动下滑 |

最小用法：

```lua
function fixed_update(ctx)
    local x = axis(ctx, "MoveX")
    local z = axis(ctx, "MoveY")
    if action_pressed(ctx, "Jump") and character_is_grounded(ctx) then
        character_jump(ctx, 5.0)
    end
    character_simple_move(ctx, x * 5.0, 0.0, z * 5.0)
end
```

> **坐标约定**：实体原点是角色的**脚底**（不是胶囊中心）。所以把一个角色
> 拖到 y = 0，它就正好站在地平面上。
>
> **想从上方俯视/第三人称跟随**：读 `pos(ctx)` 拿到的是脚底位置，
> 相机目标要自己加约 1.6m（身高）。

### 4.5 输入

| 函数 | 说明 |
|---|---|
| `action_down(ctx, "Jump")` | 动作是否按住 |
| `action_pressed(ctx, "Jump")` | 动作是否**本帧刚按下** |
| `action_released(ctx, "Jump")` | 动作是否**本帧刚松开**。组合键在主键松开时报告，按主键按下时的修饰键匹配 |
| `axis(ctx, "MoveX")` | 轴的值（-1 … 1） |
| `pad_button_down(ctx, "south")` | 手柄按键是否按住（任意一台；`south`/`east`/`west`/`north`、`left_bumper`、`left_trigger`、`dpad_up`…） |
| `pad_axis(ctx, "left_x")` | 手柄轴：摇杆 `left_x`/`left_y`/`right_x`/`right_y` 为 -1…1（`+y` 向上），扳机 `left_trigger`/`right_trigger` 为 0…1 |
| `pad_connected(ctx)` | 是否有手柄连着 |
| `touch_count(ctx)` | 当前按着的手指数量 |
| `touch_ids(ctx)` | 按编号升序返回本步可查的触点编号数组，包含本步刚结束或取消的触点。设备编号不一定连续 |
| `touch(ctx, id)` | 触点表 `{x, y, force, phase}`（`phase` = `started`/`stationary`/`moved`/`ended`/`cancelled`）；不在时返回 nil。**第一根手指同时驱动鼠标左键**，`ui_*` 按钮在触摸屏上照常可点。坐标与 `mouse_pos` 一致，无压力读数时 `force` 为 0。触点离开可见视口视为取消，不触发点击 |
| `key_down(ctx, "W")` / `key_pressed(ctx, "W")` | 直接按物理键位查询 |
| `mouse_down(ctx, "Left")` / `mouse_pressed(ctx, "Left")` | 鼠标按键 |
| `mouse_pos(ctx)` / `mouse_delta(ctx)` / `scroll(ctx)` | 指针状态 → `{x, y}` 表 |

动作名来自项目清单登记的输入映射（见第五节）。改按键不用改脚本。

### 4.6 时间与日志

| 函数 | 说明 |
|---|---|
| `delta(ctx)` | 本次脚本步长（秒，已按时间缩放，暂停时为 0） |
| `time(ctx)` | 游戏已运行的总时长（秒，同样已缩放；暂停时不增长） |
| `time_scale(ctx)` | 当前时间缩放系数（默认 `1.0`） |
| `set_time_scale(ctx, scale)` | 设置脚本时间缩放，`0` = 暂停脚本时钟，`0.3` = 慢动作，`2.0` = 二倍速 |
| `game_paused(ctx)` / `set_game_paused(ctx, paused)` | 读取或设置当前场景的游戏暂停状态，独立于脚本倍率 |
| `log(ctx, msg)` / `warn(ctx, msg)` / `error(ctx, msg)` | 写入脚本日志 |

#### 时间缩放（`set_time_scale`）

脚本时间倍率控制 `delta(ctx)`、`time(ctx)` 和 `fixed_update` 的派发。宿主仍按固定步推进物理、粒子和音频，要暂停整个游戏请用 `set_game_paused`。

```lua
-- 按 Esc 暂停脚本时钟，update 仍能接收恢复按键
function update(ctx)
    if key_pressed(ctx, "Escape") then
        set_time_scale(ctx, 1.0 - time_scale(ctx))   -- 0 ↔ 1 切换
    end
end
```

- 倍率为 0 时，`update` 照常执行，`delta(ctx)` 为 0，`time(ctx)` 停止增长，运行时跳过 `fixed_update`。
- 在钩子里调用 `set_time_scale` 后可立即读到新倍率。它从下一个模拟步开始影响时间推进。

#### 游戏内暂停

请求值可立即读取，从下一步切换。暂停时仍更新 UI 布局、按键和指针。已挂载的脚本只运行 `paused_update`，`delta` 为零，游戏时间、物理、动画、原生行为、粒子保持不动，普通声部默认冻结。恢复沿用原时间倍率。切场后新场景正常运行。

需要在暂停时压低环境音并保留菜单提示声时，在游戏脚本的 `start` 中调用 `set_pause_mix(ctx, 0.25, 0.15)`，在 `paused_update` 确认按钮点击后调用 `play_ui_sound(ctx, "Resources/Audio/Beep.wav", 0.5, 1)`。把路径换成项目中的按钮音。普通声部用 0.15 秒过渡到四分之一增益，解除暂停后用相同时长恢复。编辑器的 **Pause** 不触发游戏脚本的暂停过渡。

在面板下创建一个按钮，把脚本挂到按钮上。将 `panel` 改成实际面板编号。在 Game 取得焦点后按 P 打开，按 Enter、空格、P 或点击按钮返回。恢复逻辑必须放进暂停回调，普通 `update` 在这期间不会执行。

```lua
local panel = 12
function start(ctx)
    ui_set_visible(ctx, panel, false)
end
function update(ctx)
    if key_pressed(ctx, "P") then
        ui_set_visible(ctx, panel, true)
        ui_set_focus(ctx, self_id(ctx))
        set_game_paused(ctx, true)
    end
end
function paused_update(ctx)
    if game_paused(ctx) and (key_pressed(ctx, "P") or ui_clicked(ctx, self_id(ctx))) then
        ui_clear_focus(ctx)
        ui_set_visible(ctx, panel, false)
        set_game_paused(ctx, false)
    end
end
```

非法值处理：负值钳到 `0`，超过 `100` 钳到 `100`，`NaN` / `∞` 直接忽略（保住上一档，
不会把游戏静默冻住）。

### 4.7 每实体状态

| 函数 | 说明 |
|---|---|
| `state_get(ctx, key)` | 取值；没设过返回 `nil`（用 `== nil` 判空） |
| `state_get_or(ctx, key, default)` | 取值，缺省时返回 `default` |
| `state_set(ctx, key, value)` | 写入 |
| `state_has(ctx, key)` / `state_remove(ctx, key)` / `state_clear(ctx)` | 其它操作 |

### 4.8 数学

| 函数 | 说明 |
|---|---|
| `vec3(x, y, z)` / `vec2(x, y)` | 构造向量（Lua 表 `{x=, y=, z=}`） |
| `vlength(v)` / `vlength_squared(v)` / `vnormalized(v)` | 向量长度 / 归一化 |
| `vdot(a, b)` / `vcross(a, b)` / `vdistance_to(a, b)` | 向量运算 |
| `vadd(a, b)` / `vsub(a, b)` / `vmul(v, s)` | 加减 / 标量乘 |
| `vlerp(a, b, t)` | 插值 |
| `vtostring(v)` | 格式化成字符串（调试用） |
| `v.x` / `v.y` / `v.z` | 分量（可读写） |
| `clamp(v, lo, hi)` / `lerpf(a, b, t)` | 数值工具 |
| `deg_to_rad(d)` / `rad_to_deg(r)` | 角度换算 |

> 向量是普通 Lua 表，**没有 `a + b` 运算符重载** —— 算术走上面的 `v*` 具名函数，
> 或取分量做标量运算（`p.x + 1.0`）。Lua 标准库的 `math.sin` / `math.cos` /
> `math.sqrt` / `math.abs` / `math.min` / `math.max` 也可直接用。

### 4.9 动画：剪辑切换、状态机与叠加层

| 函数 | 说明 |
|---|---|
| `set_anim_clip(ctx, clip)` | 直接切**基础层**剪辑（使用动画组件的交叉淡入配置） |
| `set_anim_speed(ctx, speed)` | 基础层倍率（钳在 0~100；0 = 冻结；状态机模式下由状态表覆盖） |
| `set_anim_looping(ctx, looping)` | 基础层是否循环（状态机模式下由状态表覆盖） |
| `set_anim_fade_time(ctx, seconds)` | 换剪辑 / 换状态的淡入时长（钳在 0~10；0 = 硬切） |
| `set_anim_param(ctx, name, value)` | 写**自己实体**的动画状态机参数（键不存在就创建） |
| `set_anim_additive_clip(ctx, clip)` | 切叠加层剪辑（硬切；没配叠加层 = no-op） |
| `set_anim_additive_weight(ctx, value)` | 写**自己实体**叠加层的权重（自动钳在 0~1） |

**直接控制 vs 状态机**：配了可用状态机（`animation.state` 组件的 `machine` 的 entry 指得到状态）
时，`clip` / `speed` / `looping` 由状态表决定 —— 前四个 setter 仍会写字段，但
实际播放不跟着变。要让脚本驱动状态机，用
`set_anim_param` 推转移条件；要直接切剪辑，先把机器配置去掉。

`set_anim_clip` 只改**基础层剪辑**，不碰 `autoplay` / `speed` / `looping`，所以
`autoplay = false` 的实体会切完仍停在第一帧。淡入时长统一由 `fade_time` 决定
（`set_anim_fade_time` 写的就是它）：下一帧动画钟看到剪辑名变化，就从旧剪辑交叉
淡入；`fade_time = 0` 或切换时没在播 → 硬切。混合由动画系统计算。

所有 setter 只作用于**调用者自己**的实体；没挂动画组件 → 静默 no-op（通用移动
脚本可以挂在任意实体上，不用先探测组件）。`speed` / `fade_time` 的越界值会被钳住，
非有限值（NaN / inf）直接忽略。

```lua
-- 没有状态机时直接切：进门播 Attack（不循环、淡入 0.1s），0.8 秒后回 Idle。
-- 配了状态机时请改用 set_anim_param 驱动转移（直接 setter 会被状态表覆盖）。
function start(ctx)
    set_anim_fade_time(ctx, 0.1)
    set_anim_looping(ctx, false)
    set_anim_clip(ctx, "Attack")
end

function update(ctx)
    local t = state_get_or(ctx, "attack_t", 0.0) + delta(ctx)
    state_set(ctx, "attack_t", t)
    if t >= 0.8 then
        set_anim_looping(ctx, true)
        set_anim_clip(ctx, "Idle")
        state_set(ctx, "attack_t", 0.0)
    end
end
```

状态机（`animation.state` 组件的 `machine`）的转移求值在引擎侧每帧自动跑；脚本只负责把
"现在多快 / 要不要攻击"这类**信号**推进参数表。没挂动画组件或没配机器时
`set_anim_param` **静默无操作** —— 通用移动脚本可以挂在任意实体上，不用先探测组件。

叠加层（`animation.animator` 的 `additive_clip` 等字段）是叠在基础姿势上的一层**增量**（增量 = 叠加剪辑
当前帧 − 它的第 0 帧），`weight` 决定幅度：`set_anim_additive_weight` 同样在
没配叠加层时**静默无操作**。经典用法是"受击晃动淡入再淡出"：平时 0，挨打瞬间
拉到 1 再随时间衰减回去。`set_anim_additive_clip` 换叠加剪辑是**硬切**（叠加层
没有交叉淡入）；想平滑就先拉权重到 0、换好再拉回。

```lua
-- 速度驱动 Idle/Walk/Run（阈值见场景 JSON 里的 transitions），
-- 叠加层权重按 sin 波起伏（走动时的"呼吸/弹跳幅度"看得见地变化）
function update(ctx)
    set_anim_param(ctx, "speed", vlength(velocity(ctx, self_id(ctx))))
    set_anim_additive_weight(ctx, 0.3 + 0.3 * math.sin(time(ctx) * 4.0))
end
```

示例见 [FoxLocomotion.lua](../projects/XGame/Scripts/FoxLocomotion.lua)。

### 4.10 混合层栈

| 函数 | 说明 |
|---|---|
| `set_anim_layer_weight(ctx, name, value)` | 写**自己实体**层栈中按层名匹配的层的权重（自动钳在 0~1） |
| `set_anim_layer_clip(ctx, name, clip)` | 按层名切该层剪辑（硬切；层名不存在 = no-op） |
| `set_anim_layer_param(ctx, layer, name, value)` | 写指定混合层自己的状态机参数（只影响该层；机器不存在 = no-op） |

### 4.11 形变目标（morph target）

| 函数 | 说明 |
|---|---|
| `morph(ctx, id, target)` | 读实体第 `target` 个形变目标的权重；没有这个目标返回 `0` |
| `set_morph(ctx, id, target, value)` | 写形变目标权重（钳在 0~1，可稀疏写；返回是否写入） |

形变目标（blend shape）是顶点级的表情 / 形变：`0` = 基准形状，`1` = 完全变成
那个目标。`target` 是**下标**，顺序与模型里 `targets[]` 一致。

- **钳位**：写 `5.0` 存 `1.0`，`NaN` / `inf` 直接拒绝（返回 `false`），
  越界下标（≥256）也拒绝 —— 脚本算错不该把场景文件撑爆。
- **稀疏写**：`set_morph(ctx, id, 5, 1.0)` 会把 0..5 补成 0，其余表达式不用先
  把整张表铺平。
- 权重存放在 `render.morph` 的 `weights` 列表中，写入通过命令队列结算。
- **动画优先**：剪辑里带权重轨道时（口型 / 表情动画），动画值**覆盖**这里写的
  值 —— 与 Unity 一致，被动画驱动的属性不听手动覆盖。要"动画之上再叠一层"，
  把这个目标做成单独的剪辑，别指望手动相加。

```lua
-- 受击时闭眼 0.2 秒（假设模型的目标 0 是 blink）
function start(ctx)
    state_timer = 0
end

function update(ctx)
    state_timer = state_timer + delta(ctx)
    set_morph(ctx, self_id(ctx), 0, state_timer < 0.2 and 1.0 or 0.0)
end
```

层栈（`animation.layers` 组件）里每层可以是 Additive（加增量）或 Override（整段覆盖），
配**骨骼遮罩**后就是"只管某个部位"的层（如只盖上半身、腿照走）。每层还可配
自己的 `machine`：参数、当前状态、播放时钟与交叉淡入都互相独立；基础机器管腿，
`upper` 机器可以单独在 Aim / Fire 间转移。脚本用
`set_anim_layer_param(ctx, "upper", "fire", 1)` 只推这一台机器，不会改基础层或别层。
脚本按层的
**名字**查找：重名按栈内顺序取第一个命中，层名不存在 / 没挂动画组件时**静默无操作**
（同 `set_anim_param`，通用脚本不需要先探测组件）。`set_anim_layer_clip` 只改
**没有可用机器的直接剪辑层**，并把该层时钟归零；配了可用机器时实际剪辑仍由
状态表覆盖。直接换层剪辑保持硬切；机器转移则按该层 `fade_time` 或逐条 `duration`
交叉淡入。

```lua
-- 走路段把 "upper" 层（Override + 遮罩 = 上半身）开到 0.6，其他段归 0 ——
-- 走路上半身张望、跑动时恢复自然摆臂（层配置见场景 JSON 的 animation.layers）
function update(ctx)
    local t = time(ctx) % 7.5
    if t >= 2.5 and t < 5.0 then
        set_anim_layer_weight(ctx, "upper", 0.6)
    else
        set_anim_layer_weight(ctx, "upper", 0.0)
    end
end
```

示例见 [FoxLocomotion.lua](../projects/XGame/Scripts/FoxLocomotion.lua)（按时间分段推
`"upper"` 层权重）。

### 4.12 音频

| 函数 | 说明 |
|---|---|
| `play_sound(ctx, clip, volume, pitch)` | 播一次**非空间化**音效（UI 音、提示音） |
| `play_ui_sound(ctx, clip, volume, pitch)` | 播放一次非空间化界面声。游戏暂停时仍可播放，走音效组、主输出和玩家音量，不经过暂停衰减 |
| `set_pause_mix(ctx, gain, seconds)` | 本场景普通声部在暂停时继续采样，增益钳到 0 至 1。按秒线性淡入淡出，零秒立即切换，中途反转从当前值开始。时长为负或参数非有限时报错。切场恢复默认冻结行为 |
| `play_sound_at(ctx, clip, x, y, z, volume)` | 播一次**空间化**音效（3D 定位，随距离衰减） |
| `stop_sound(ctx, clip)` | 停止某个 clip 的**全部**在播实例 |
| `stop_all_sounds(ctx)` | 停止所有声音（脚本播的 + 组件 autoplay 的） |
| `set_listener(ctx, x, y, z, fx, fy, fz)` | 设置听者位置与朝向（`fx/fy/fz` 是朝前向量） |
| `set_master_volume(ctx, v)` | 主音量（`0.0` 静音，`1.0` 原音量） |
| `play_sound_bus(ctx, clip, bus, volume, pitch)` | 播一次非空间化音效并归入音量总线（`bus`：`sfx` / `bgm` / `voice`） |
| `play_sound_at_bus(ctx, clip, x, y, z, bus, volume)` | 播一次空间化音效并归入音量总线 |
| `set_bus_volume(ctx, bus, v)` | 设一条音量总线的音量（`0.0` 静音 ~ `1.0` 原音量），立即作用于该组**已在响**的声音 |
| `bus_volume(ctx, bus)` | 读一条音量总线的当前音量；总线名未知返回 `nil` |

`clip` 是**项目相对路径**（如 `"Resources/Audio/Beep.wav"`）。`volume` / `pitch`
都是 `1.0` 为基准（pitch 同时改速度与音高）。

```lua
-- 起跳给个一次性音效（pitch 拉高听起来更"弹"）
function update(ctx)
    if action_pressed(ctx, "Jump") then
        play_sound(ctx, "Resources/Audio/Beep.wav", 0.6, 1.5)
    end
end
```

**音量总线** 分为 `sfx`（音效）、`bgm`（音乐）和 `voice`（对白）。
`set_bus_volume` 立即影响该组正在播放的声音。脚本总线名忽略大小写，`music` 是 `bgm` 的别名。
播放或设置分组音量时，未知名字会告警并跳过。用 `set_master_volume` 调主音量。
[场景音源](../xgc/docs/user-guide.md#试听和替换音频)的 `master` 表示跳过分组，Lua 的分组接口仍只接受上述三组及其别名。

> 没有音频设备时这些调用照样安全（引擎无声降级、照常受理），脚本不必探测。
> 可用 `audio.listener` 组件指定听者。环境音和机关音可挂载 `audio.source` 组件，
> `play_sound` 系列适合"事件驱动"的一次性音效。

### 4.13 材质

材质分两层，互相正交：

- **共享资产**（`.mat`）：颜色 / 金属度 / 粗糙度 / albedo，跨实体复用；
- **实体覆盖**（`render.material`）：只对这个实例逐字段打补丁，在资产结果之上生效。

| 函数 | 说明 |
|---|---|
| `material_asset(ctx, id)` | 读实体引用的材质资产路径（没有 → 空串） |
| `set_material_asset(ctx, id, path)` | 指向一份 `.mat`（项目相对路径）；传 `""` 恢复模型自带材质 |
| `set_material(ctx, id, r, g, b, a, metallic, roughness)` | **一次性**写内联覆盖（颜色是线性 RGBA；金属度 / 粗糙度自动钳到 0..1） |
| `clear_material(ctx, id)` | 清掉内联覆盖（不影响共享资产） |

```lua
function start(ctx)
    local me = self_id(ctx)
    -- 复用项目里的材质资产（路径带 GUID 也行；建议写项目相对路径）
    set_material_asset(ctx, me, "Resources/Materials/Wood.mat")
    -- 只给这个实例压一点红 + 更粗糙
    set_material(ctx, me, 0.9, 0.35, 0.25, 1.0, 0.0, 0.8)
end
```

> 资产引用失效时，用 `xgc check <项目目录>` 检查资产和 GUID。
> 共享资产负责"这是什么材质"，覆盖负责"这个实例怎么微调"；调
> `set_material` 不会清掉 `set_material_asset` 设过的资产。

### 4.14 粒子

粒子是**声明 + 运行态请求**两层：发射器参数（`rate` / `lifetime` / `gravity` / ...）
在场景文件里，脚本只管"现在喷不喷、炸多少颗"。

| 函数 | 说明 |
|---|---|
| `particle_emitting(ctx, id)` | 读开关（没挂发射器 → false） |
| `set_particle_emitting(ctx, id, bool)` | 开 / 关持续发射 |
| `particle_burst(ctx, id, n)` | 立刻炸出 n 颗（可累积：连按两帧 = 两次相加） |
| `set_particle_rate(ctx, id, r)` | 改发射速率（颗/秒；非有限值钳 0） |

```lua
function start(ctx)
    local me = self_id(ctx)
    -- 默认持续喷；命中后改成一次性爆发
    set_particle_emitting(ctx, me, false)
end

function on_collision_enter(ctx, other)
    particle_burst(ctx, self_id(ctx), 30)  -- 撞一下炸一团火花
end
```

> 没挂发射器时全部静默 no-op（不会凭空创建组件）。`burst` 是**一次性**请求位：
> 模拟层当帧消费后清零，所以"按下开火键 → 这一帧看见火花"。参数在场景里调，
> 运行期改请改字段本身（`particle.emitter`）。

#### 过场时间轴

| 函数 | 说明 |
|---|---|
| `play_cutscene(ctx, id)` | 请求在本步末从第 0 帧播放指定实体的 `animation.cutscene`。返回是否接受请求。每个场景同时播放一个过场。缺失的机位、发射器和无效轨道会让这一步失败 |
| `skip_cutscene(ctx)` | 请求在本步末恢复之前的活动机位。只补发剩余的 **Fire on Skip** 事件。重复请求返回 false |
| `cutscene_status(ctx)` | 返回当前过场的 `id`、`playing`、`frame`、`finished`、`skipped` 和 `events` 名称数组。播放请求待处理时帧号为 -1。每步采样结果供下一次正常更新读取，结束标记只保留一步 |

在 [Timeline](../xgc/docs/user-guide.md#制作通关镜头) 添加名为 `finish` 的事件，勾选 **Fire on Skip**。给同一个对象挂载下面的脚本。将 `Interact` 换成项目的跳过动作。过场期间，角色控制脚本也需在 `playing` 时跳过移动输入。物理仍按固定步推进。

```lua
function start(ctx)
    play_cutscene(ctx, self_id(ctx))
end

function update(ctx)
    local s = cutscene_status(ctx)
    if s.id ~= self_id(ctx) then return end
    for _, name in ipairs(s.events) do
        if name == "finish" and not save_get(ctx, "reward_paid") then
            save_set(ctx, "reward_paid", true)
            save_set(ctx, "coins", (save_get(ctx, "coins") or 0) + 1)
            save_game(ctx, "finish")
        end
    end
    if s.playing and action_pressed(ctx, "Interact") then
        skip_cutscene(ctx)
    end
end
```

事件数组可供多个脚本读取。游戏只指定一个接收者负责奖励，避免重复派发。使用存档变量需要宿主绑定用户数据目录。

### 4.15 游戏 UI

UI 元素也是实体（`ui.element`），id 与其它实体通用。颜色参数是 **sRGB 0..1**
（引擎内部转线性）；坐标是**视口物理像素**，锚点是父矩形的归一化坐标（0..1）。

| 函数 | 说明 |
|---|---|
| `ui_set_text(ctx, id, text)` | 写入普通文本或[多语言词条引用](../xgc/docs/user-guide.md#六语界面) |
| `ui_text(ctx, id)` | 读回原始文本，含词条 ID 和参数。显示时才翻译。不存在返回空串 |
| `ui_set_text_size(ctx, id, size)` | 字号（像素） |
| `ui_set_text_color(ctx, id, r, g, b, a)` | 文字颜色 |
| `ui_set_text_align(ctx, id, "left"\|"center"\|"right")` | 水平对齐 |
| `ui_set_bg_color(ctx, id, r, g, b, a)` | 背景色 |
| `ui_set_radius(ctx, id, radius)` | 圆角半径 |
| `ui_set_visible(ctx, id, visible)` / `ui_visible(ctx, id)` | 显隐（连带整棵子树） |
| `ui_set_enabled(ctx, id, enabled)` / `ui_enabled(ctx, id)` | 是否接受点击（按钮禁用态半透明） |
| `ui_has(ctx, id)` | 这个实体是不是 UI 元素 |
| `ui_clicked(ctx, id)` | **本帧**完成了一次"在元素上按下并在元素上松开" |
| `ui_hovered(ctx, id)` | 本帧指针停在元素上 |
| `ui_focused(ctx, id)` | 焦点是否在这个元素上 |
| `ui_set_focus(ctx, id)` | 把焦点交给这个按钮（只认可见且可交互的 `Button`） |
| `ui_clear_focus(ctx)` | 清空焦点 |
| `ui_set_rect(ctx, id, ax0, ay0, ax1, ay1, ox0, oy0, ox1, oy1)` | 一次设定锚点 + 偏移 |
| `ui_set_anchor(ctx, id, ax0, ay0, ax1, ay1)` | 只改锚点 |
| `ui_set_offset(ctx, id, ox0, oy0, ox1, oy1)` | 只改偏移 |
| `ui_set_size(ctx, id, w, h)` | 改尺寸（左上角不动） |
| `ui_set_pos(ctx, id, x, y)` | 改位置（相对父矩形左上角） |
| `ui_set_image(ctx, id, path)` | 换图片 |
| `ui_set_image_tint(ctx, id, r, g, b, a)` | 图片着色 |
| `ui_set_fill(ctx, id, t)` | 填充比例 `0..1`（血条：从左往右裁剪） |
| `ui_spawn_label(ctx, text, x, y, size)` | 生成文本，返回 id（父 = 屏幕根） |
| `ui_spawn_button(ctx, text, x, y, w, h)` | 生成按钮，返回 id |
| `ui_spawn_panel(ctx, x, y, w, h)` | 生成面板，返回 id |
| `ui_spawn_image(ctx, path, x, y, w, h)` | 生成图片元素，返回 id |

```lua
-- 挂在 HUD.Button 上，计数由游戏维护，切换语言无需重写文字。
local clicks, count = 0, 0

function start(ctx)
    count = entity_id(ctx, "HUD.ClickCount")
end

function update(ctx)
    if ui_clicked(ctx, self_id(ctx)) or action_pressed(ctx, "Interact") then
        clicks = clicks + 1
        if count ~= 0 then
            ui_set_text(ctx, count, "loc://hud.count?n=" .. clicks)
        end
    end
end
```

完整示例见 [HudDemo.lua](../projects/XGame/Scripts/HudDemo.lua) 和[词条表](../projects/XGame/locales.ron)。

> **点击语义**：按下之后指针被"捕获"——拖出元素再拖回来松开仍然算点击，
> 拖到别处松开才算取消（桌面按钮的惯例）。
>
> **本帧状态**：`ui_clicked` / `ui_hovered` 只在**当帧**为真，必须在 `update`
> 里读；`fixed_update` 里读会漏（固定步长一帧可能跑 0 次或多次）。
>
> **焦点**：`ui_focused` 问的是"方向键 / 摇杆现在选着谁"。`ui_set_focus` 只认
> **可见且可交互的 Button**（别的目标是彻底 no-op，与导航的准入条件同一条规则），
> 会把其它元素的焦点一并清掉，并在**下一帧**成为方向键的出发点 —— 与「脚本改
> UI 矩形下一帧才参与命中」同一条时序。`ui_clear_focus` 之后回到"没选过"，
> 下次推方向键重新选第一个。菜单"一开就选中默认项"用它。
>
> **没有 UI 时**这一切都是空操作：`ui_set_*` 找不到实体就静默返回，
> 不报错（与其它"容错优先"的 API 一致）。

### 4.16 相机与朝向

挂载 `render.camera` 组件后，用 `set_pos` 或 `set_entity_pos` 移动相机，用 `look_at` 调整朝向。

| 函数 | 说明 |
|---|---|
| `look_at(ctx, x, y, z)` | 让**自己**的 +Z 指向世界坐标点（只改朝向、不改位置） |
| `look_at_entity(ctx, id)` | 让**自己**看向另一个实体（目标不存在则不动） |
| `active_camera(ctx)` | 当前主相机的实体 id（`0` = 场景里没有相机实体） |
| `set_active_camera(ctx, id)` | 把 `id` 设为**唯一**主相机（其它相机全部关掉） |
| `camera_fov(ctx, id)` | 垂直视场角（度）；不是相机 → `nil` |
| `set_camera_fov(ctx, id, deg)` | 改视场角（钳在 1..179），变焦自己按 `delta` 插值 |

语义要点：

- **`look_at` 只改朝向**。跟随相机是"先摆位置、再看向目标"两步；合成一个 API
  的话，相机每帧都会被拽到目标旁边。
- **相机本地的 +Z 是镜头朝向**（glTF 的模型正面也是 +Z，与 `forward(ctx)` 一致）。
  单位旋转的相机看向世界 +Z。
- **`set_active_camera` 是独占式的**：解析规则是"第一个 `active` 的相机"，
  只置 true 的话第二台永远轮不到。
- 相机**能被父节点带着走**：挂在角色下面就是肩视角 —— 位置自动跟随父层级，
  `look_at` 会把父节点的旋转一起抵消掉。

跟随相机的最小写法：

```lua
local OFFSET = { x = 4.2, y = 2.8, z = 3.6 }

function update(ctx)
    local target = entity_id(ctx, "Fox")
    if target == 0 then return end
    local p = entity_pos(ctx, target)
    set_pos(ctx, p.x + OFFSET.x, p.y + OFFSET.y, p.z + OFFSET.z)
    look_at(ctx, p.x, p.y + 1.0, p.z)   -- 看向胸口
end
```

完整样例见 [CameraFollow.lua](../projects/XGame/Scripts/CameraFollow.lua)（场景里的 "Main Camera"
实体就是它驱动的，Play 态视口显示的正是这台相机）。

> **想让相机绕到角色背后**（真正的第三人称）：把偏移换成"朝向的反方向"——
> `local f = entity_forward(ctx, target)` 之后
> `set_pos(ctx, p.x - f.x * 5.0, p.y + 2.6, p.z - f.z * 5.0)`。
> 样例场景没用这个写法，因为正中有座箱塔会挡住视线（实测截图确认过）。

---

### 4.17 场景切换

| 函数 | 说明 |
|---|---|
| `current_language(ctx)` | 读取[玩家设置](../xgc/docs/user-guide.md#玩家设置)中已生效的语言代码，依次为简体中文 `zh-CN`、繁體中文 `zh-TW`、English `en`、日本語 `ja`、한국어 `ko`、Русский `ru`。启动时默认 `zh-CN`，保存后下一次脚本调用可读，切场保留。 |
| `current_scene(ctx)` | 当前场景的**项目相对路径**（如 `"scenes/showcase.json"`；`""` = 宿主没告诉运行时） |
| `load_scene(ctx, path)` | 请求切换到 `path`（项目相对路径）。**本帧末尾**才生效 |
| `scene_count(ctx)` | 发布清单里的关卡数（`0` = 没配清单） |
| `scene_index(ctx)` | 当前场景在清单里的下标（**0 起**；`nil` = 没配清单，或当前场景不在清单里） |
| `load_scene_at(ctx, i)` | 切到清单里的第 `i` 关（**0 起**）。越界时报告错误，不提交切换请求 |

在 [XGame 清单模板](../projects/XGame/project.xgc.in)中，`scene_catalog.files` 登记场景键和来源。切场使用已登记的项目相对 JSON 路径，烘焙后沿用相同的场景键。`entry_scene` 决定启动场景，`scene_count`、`scene_index` 和 `load_scene_at` 按 `build_order` 计算。下标从 0 开始，不应假定启动场景排在首位。

下面的脚本在展示场景按 Enter 进入角色场景。

```lua
function update(ctx)
    if current_scene(ctx) == "scenes/showcase.json" and key_pressed(ctx, "Enter") then
        load_scene(ctx, "scenes/character.json")
    end
end
```

按索引进入下一关前，先检查当前场景是否在列表里，以及下一关是否存在。

```lua
function update(ctx)
    local i = scene_index(ctx)
    if i ~= nil and i + 1 < scene_count(ctx) and key_pressed(ctx, "Enter") then
        load_scene_at(ctx, i + 1)
    end
end
```

[运行宿主](../xgc/crates/xgc-host/src/save.rs)在模拟步末依次处理存档、读档和显式切场，每类只取最后一次登记的请求。不要在同一步同时请求读档和切场，否则显式切场会覆盖刚刚读档的场景。目标加载失败时输出诊断并保留当前场景。运行期切场不会重写项目文件。

### 4.18 存档与变量（SaveGame）

槽名相对于[当前用户、用途与游戏身份](../xgc/docs/user-guide.md#用户数据与存档)。编辑器 Play、正式游玩和自动化各有独立进度。读档失败时查看 Play 诊断或播放器错误输出。

| 函数 | 说明 |
|---|---|
| `save_game(ctx, slot)` | 请求存档到 `Saves/<slot>.sav`。**本帧末尾**才写盘 |
| `load_game(ctx, slot)` | 请求读档。**本帧末尾**生效；存档场景与当前不同时先切场景 |
| `has_save(ctx, slot)` | 这个槽有没有存档（立即判，不加载） |
| `save_slots(ctx)` | `Saves/` 下直接子文件的槽名（升序数组式表，`#slots` 可用），不递归列出子目录 |
| `save_set(ctx, key, v)` / `save_get(ctx, key)` / `save_remove(ctx, key)` | 全局变量 |
| `entity_save_set(ctx, id, k, v)` / `entity_save_get(ctx, id, k)` | 每实体变量 |

**存什么**：每个实体的局部变换 + 刚体速度，加上你自己写进来的变量。**不存**脚本
`state_*`（那是 Lua 值，可能是表 / 函数）、不存时钟、也不"复活"存档之后才生成的
实体 —— 读档是"把现在这些实体的状态拨回去"，不是"重建那一刻"。

```lua
-- 存档：血量这种玩法数据自己写进变量，引擎不知道它的语义
function save_now(ctx)
    local me = self_id(ctx)
    entity_save_set(ctx, me, "hp", 75)
    save_set(ctx, "coins", 12)
    save_set(ctx, "checkpoint", "gate")
    save_game(ctx, "slot1")
end

-- 读档：变量会在**同一帧末尾**恢复，下一帧的钩子里就能读到
function load_now(ctx)
    load_game(ctx, "slot1")
end

function start(ctx)
    local hp = entity_save_get(ctx, self_id(ctx), "hp")
    if hp then set_health(hp) end
end
```

语义要点：

- **请求式**：`save_game` / `load_game` 只登记，帧末统一结算（与 `load_scene`
  同一时机）。所以"存完立刻读回来验证"要等下一帧 —— 用 `has_save` 判存在性。
- **变量只收数字 / 布尔 / 字符串**，其它类型 `save_set` 回 `false` 且不写。
  `NaN` / `∞` 一律拒绝（读回来会让物理与渲染出怪）。
- **全局变量跨场景保留**（与脚本全局变量同款语义），**实体变量跟着实体走**：
  切场景、实体销毁时清空。
- **读档是替换不是合并**：存档里没有的键会被清掉（否则"读档后血条显示上一次的数"）。
- **实体对不上就跳过**，数量写进日志（`跳过 N 个`）；不会生成新实体。
- 槽名沿用相对路径校验规则。`slot` 里写 `../x`、盘符、`a:b`、`CON`
  会被拒绝（错误日志），`slot1` 与 `slot1.sav` 落到同一个文件。

---


## 五、输入映射（`input.ron`）

[新建工程](../xgc/docs/user-guide.md#从空文件夹创建工程)会自动登记 `input: Some("input.ron")`。已有工程以 `project.xgc` 的 `input` 字段为准。若为 `None`，只复制映射文件不会启用按键。需要时在清单中登记工程相对路径，重新打开工程。完整示例见 [XGame 输入映射](../projects/XGame/input.ron)。

```ron
InputMap(
    actions: {
        "Jump": [Key(Space)],
        "Fire": [Mouse(Left), Key(ControlLeft)],   // 一个动作可以绑多个键
    },
    axes: {
        "MoveX": (positive: [Key(KeyD)], negative: [Key(KeyA)]),
    },
)
```

- `Key(...)` 里是**物理键位**（与键盘布局无关），命名与 W3C `KeyboardEvent.code` 一致：
  `KeyW` / `Digit1` / `Space` / `ArrowUp` / `ShiftLeft` / `Numpad0` …
- `Mouse(...)`：`Left` / `Right` / `Middle` / `Back` / `Forward`
- `Combo(key: KeyS, ctrl: true)`：修饰键组合，四个修饰位是**精确匹配**
- `axes` 里一条轴的值 = `positive 是否按住` − `negative 是否按住`（-1 … 1），
  正负同时按住会**抵消为 0**

---

## 六、引擎的容错行为

- `xgc check <项目目录>` 检查脚本语法。实例化挂载时还会执行顶层代码，顶层抛错会导致装载失败。
- [脚本运行时](../xgc/crates/xgc-script/src/runtime.rs)记录钩子错误。发生脚本错误时，宿主返回带帧号的错误，并丢弃本步未执行的切场、存读档和粒子发射请求。
- 死循环受[指令预算](../xgc/crates/xgc-script/src/budget.rs)限制，默认 20 万条指令。超限会中断调用并报告错误。
- 编辑器通过 `poll_script_reload` 在模拟步之间检查已挂载脚本的变化。写完脚本后先用项目检查命令确认语法，再运行场景检查顶层初始化和钩子行为。

---

## 七、和其它系统的分工

- **动态刚体由物理驱动**：`set_pos` 会被物理下一帧覆盖。
  想影响动态体用 `set_velocity` / `apply_impulse` / `apply_force`。
- **运动学刚体由脚本驱动**：`set_pos` / `set_rot` 每帧推给物理，它再去推动别人。
  想让脚本控制位置，就把实体的物理类型设成 `Kinematic`。
- **纯视觉实体**（无物理组件）**不被物理碰**：脚本想怎么摆就怎么摆。
