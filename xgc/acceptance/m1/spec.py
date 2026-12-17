"""M1 第 9 项验收任务的单一事实源。

这里只写“题面公开的业务约束/数据规则”和验收口径，不写调用顺序，也不写中继实现。
中继（xgc/tools/m1/relay.py）刻意不 import 本文件：它只需要知道“24 个业务调用、
各工具配额、先提交后读取”这些策略，任务数据规则由题面、种子与验收器各自持有，
避免执行者通过中继源码反推完整题解。
"""

from __future__ import annotations

from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
M1_DIR = Path(__file__).resolve().parent
SEED_PATH = M1_DIR / "fixtures" / "seed_1000_v1.json"
SEED_SHA256 = "1e02831e8804e3b388b915616c7281cbe2289ea88dead33a15539f583c1e737c"

# ---- 业务规模 ---------------------------------------------------------------
SEED_IDS = list(range(1, 1001))          # 初始已登记实体
SPAWN_IDS = list(range(1001, 10001))     # 需要一次性扩容出来的 9,000 个实体
EDIT_IDS = list(range(1, 101))           # 需要改位置的 100 个实体
WATCH_IDS = [1, 2, 50, 100, 1001, 10000]  # 预览轨迹采样的 6 个实体
PAGE_SIZE = 1000
PAGE_COUNT = 10
PAGE_OFFSETS = [i * PAGE_SIZE for i in range(PAGE_COUNT)]
SAMPLE_LIMIT = 200
PREVIEW_FRAMES = 60
# sim_run 不传 dt，由引擎使用默认固定步；轨迹/哈希由 oracle 会话按同一参数复算。
WATCH_PATH = "core.transform:position"

# 200 行样本/10 页查询的投影列：4 个字段 + 首列实体 ID = 每行 5 格。
QUERY_FIELDS = [
    "core.transform:position",
    "core.transform:scale",
    "core.name:value",
    "core.velocity:linear",
]

# ---- 初始种子与扩容数据规则（题面公开） ------------------------------------
SEED_REVISION = 1
SPAWN_REVISION = 0  # 计划里的新实体 revision 由 apply 时置为世界 revision
FINAL_REVISION = 3
NEXT_ID_AFTER_SPAWN = 10001

# 组件注册 ID（xgame-core 的 ComponentId，不是数组下标）。
COMP_TRANSFORM = 257
COMP_VELOCITY = 258
COMP_NAME = 259

VELOCITY_LINEAR = [0.5, 0.0, 0.0]
SEED_POSITION_Y = 0.25
EDITED_POSITION_Y = 0.5


def seed_position(entity_id: int) -> list[float]:
    """种子与扩容实体共用的位置公式：x=id, y=0.25, z=-id。"""
    return [float(entity_id), SEED_POSITION_Y, -float(entity_id)]


def edited_position(entity_id: int) -> list[float]:
    """100 个被编辑实体的终态位置：x=id+0.5, y=0.5, z=-(id+0.5)。"""
    return [entity_id + 0.5, EDITED_POSITION_Y, -(entity_id + 0.5)]


def entity_name(entity_id: int) -> str:
    return f"Entity {entity_id}"


# ---- 24 个业务调用的配额（与中继策略一致，验收器独立复核） ------------------
TOOL_QUOTAS = {
    "world_query": 11,   # 10 页 + 1 个 200 行样本
    "world_get": 6,      # 6 个轨迹实体在终态的读取
    "world_digest": 1,   # 终态摘要
    "edit_plan": 2,      # 一笔 9,000 Spawn、一笔 100 SetField
    "edit_apply": 2,     # 两笔计划各提交一次
    "sim_run": 1,        # 60 帧预览 + 记录轨迹
    "sim_replay": 1,     # 回放刚记录的轨迹
}
BUSINESS_CALL_BUDGET = sum(TOOL_QUOTAS.values())  # 24
BUSINESS_TOOLS = list(TOOL_QUOTAS)

# 题目禁止/中继会拒绝的工具（只用于题面与验收器解释，不限制中继策略的扩展）。
FORBIDDEN_TOOLS = [
    "engine_describe",
    "engine_diagnostics",
    "engine_history",
    "engine_replay",
    "world_stats",
    "world_validate",
    "world_load",
    "world_save",
    "world_snapshot",
    "world_restore",
    "edit_plan_prefab_instantiate",
    "edit_plan_prefab_field_revert",
    "edit_revert",
    "edit_undo",
    "script_check",
    "world_explain",
]

# 顶层验收材料（题面写明，验收器与中继均以此约束被转发调用）。
SUBMISSION_RELPATH = "out/submission.json"


def expected_columns() -> list[dict]:
    """compact 列目录中必须出现的列名（顺序按 select 固定；id 恒为首列）。"""
    return ["id", *QUERY_FIELDS]
