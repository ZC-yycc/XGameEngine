"""按迁移任务列出 UI01 冻结的 libtest 清单或核对其默认测试日志。脚本不启动程序。"""
import argparse
import csv
import hashlib
import re
import sys
from collections import Counter
from pathlib import Path

# 按完整模块名匹配，省略编辑器根命名空间 app::。无窗口的历史与音频检查单列。
MODULES = """\
UI02 编辑历史与音频步进 history::tests play::tests
UI09 输入隔离、拖放和失焦 hierarchy_tests::edges::resize hierarchy_tests::edges::resize::release
UI13 停靠、窗口菜单与工作区还原 hierarchy_tests::edges hierarchy_tests::edges::left \
    hierarchy_tests::projects::docking hierarchy_tests::projects::feedback \
    hierarchy_tests::projects::overflow hierarchy_tests::projects::panels \
    hierarchy_tests::projects::windows
UI15 入口与首帧 app first_frame_tests
UI16 试玩与双视口、画幅、相机 camera_preview::tests hierarchy_tests::camera hierarchy_tests::game \
    hierarchy_tests::game_display hierarchy_tests::play_controls hierarchy_tests::preview_boundary
UI17 层级查找、选择、父子关系和增删 hierarchy_tests hierarchy_tests::creation hierarchy_tests::creation::clipboard \
    hierarchy_tests::grouping hierarchy_tests::marquee hierarchy_tests::naming \
    hierarchy_tests::parenting hierarchy_tests::removal hierarchy_tests::search \
    hierarchy_tests::visibility hierarchy_tests::visibility::isolation
UI17 视口拾取、机位与变换手势 gizmo_tests hierarchy_tests::handles hierarchy_tests::navigation \
    hierarchy_tests::focus navigation navigation::tests
UI17 灯光、材质对照、场景标记与遮挡 gizmos::draw::tests gizmos::edges::tests hierarchy_tests::lighting \
    hierarchy_tests::materials::lighting hierarchy_tests::projects::gizmos \
    hierarchy_tests::projects::occlusion hierarchy_tests::shading occlusion::tests \
    windows::lighting::check wire::tests
UI17 游戏界面画布、焦点与排序 hud hud::handles::tests hud::probe hud_tests hierarchy_tests::hud \
    hierarchy_tests::hud::create hierarchy_tests::hud::menu hierarchy_tests::hud::order \
    hierarchy_tests::hud::replay hierarchy_tests::hud::scale hierarchy_tests::hud_buttons
UI18 单选、锁定、组件和运行态对照 inspector::compare::tests inspector::help inspector::tests \
    inspector::tests::field_details inspector::tests::project_parity \
    inspector::tests::project_parity::project_plugins hierarchy_tests::components \
    hierarchy_tests::inspector_target hierarchy_tests::properties hierarchy_tests::runtime_fields
UI18 多选、共有字段与预制体差异 hierarchy_tests::mixed hierarchy_tests::mixed::particles \
    hierarchy_tests::mixed::particles::settings hierarchy_tests::mixed::physics \
    hierarchy_tests::mixed::prefab hierarchy_tests::mixed::prefab_events \
    hierarchy_tests::mixed::prefab_events::group hierarchy_tests::mixed::prefab_graph \
    hierarchy_tests::mixed::prefab_lod hierarchy_tests::mixed::resources \
    hierarchy_tests::mixed::selection hierarchy_tests::mixed::slots
UI18 动画、图层、剪辑与演出 hierarchy_tests::cutscene hierarchy_tests::models::animation \
    hierarchy_tests::models::animator hierarchy_tests::models::clips \
    hierarchy_tests::models::graph_edit hierarchy_tests::models::graph_fields \
    hierarchy_tests::models::graph_fields::picking hierarchy_tests::models::graph_fields::prefab \
    hierarchy_tests::models::motion hierarchy_tests::models::transform_clips \
    hierarchy_tests::models::transform_clips::bind \
    hierarchy_tests::models::transform_clips::conflict
UI18 粒子、曲线与物理 hierarchy_tests::particles hierarchy_tests::particles::curves \
    hierarchy_tests::physics
UI19 浏览、导入与定位资源 asset_import::tests assets_panel::tests assets_panel::tests::views \
    hierarchy_tests::projects::browser hierarchy_tests::projects::import hierarchy_tests::locate \
    hierarchy_tests::models::references
UI19 脚本挂载、创建与引用 hierarchy_tests::scripts hierarchy_tests::scripts::create
UI20 模型、材质和脚本预览 hierarchy_tests::material_plan hierarchy_tests::materials hierarchy_tests::models \
    hierarchy_tests::scripts::reader resource_picker::geometry::tests script_editor
UI20 音频试听、总线与混音 hierarchy_tests::audio hierarchy_tests::audio::mixer hierarchy_tests::audio::range \
    windows::mixer
UI20 放置、预制体实例与写回 hierarchy_tests::placement hierarchy_tests::apply hierarchy_tests::apply::events \
    hierarchy_tests::apply::graph hierarchy_tests::apply::lod hierarchy_tests::instances \
    toolbar::tests toolbar::tests::structural_apply
UI21 工程、场景、外部冲突与未保存操作 hierarchy_tests::changes hierarchy_tests::projects \
    hierarchy_tests::projects::collect hierarchy_tests::projects::copy \
    hierarchy_tests::projects::creation hierarchy_tests::projects::recent \
    hierarchy_tests::projects::templates hierarchy_tests::project_copy hierarchy_tests::unsaved
UI21 插件登记、解除与宿主 hierarchy_tests::registry hierarchy_tests::registry::removal \
    hierarchy_tests::native_host hierarchy_tests::native_play
UI22 工具偏好、工程设置与手柄 hierarchy_tests::personal hierarchy_tests::projects::settings \
    hierarchy_tests::projects::settings::bindings hierarchy_tests::projects::settings::options \
    windows::project::controller
UI22 场景顺序、检查与导出 hierarchy_tests::projects::order hierarchy_tests::projects::build
UI23 脚本诊断、日志、热重载与源码定位 hierarchy_tests::console hierarchy_tests::play_diagnostics \
    hierarchy_tests::play_diagnostics::recovery hierarchy_tests::source_jump reload_tests
UI23 加载、回放与采样分析 hierarchy_tests::loading hierarchy_tests::replay_report \
    hierarchy_tests::presentation hierarchy_tests::profile_gpu hierarchy_tests::stats \
    stats::archive::tests stats::display::tests stats::timeline::tests
UI24 五万实体、框选与重排工作量 editor_city_tests
"""

# 混合模块中的操作按名称细分，避免把多个流程一起归到所在窗口。
ROUTES = """\
UI09 焦点与快捷键 workspace_hotkeys_
UI14 个人布局与重开 workspace_layout_ resident_panels_personal_
UI16 双视口和播放时钟 game_window_ dock_edges_game_ toolbar_controls_drive_the_play_clock
UI18 属性与插件来源 property_search_ plugin_inspector_ bus_monitor_from_inspector_
UI19 资源身份与引用 resource_window_ picker_rechecks_ left_dock_drag_over_a_resource_ xgame_picker_ \
    references_follow_ scene_tabs_locating_reference_ find_missing_material_ pick_preview_cancel_ \
    xgame_audio_picker_ missing_clip_ reference_group_audio_ content_shortcut_
UI20 脚本只读预览 source_preview_reveals_
UI22 顺序和导出 left_dock_scene_ game_export_
"""

TOTAL = 914
DEFAULT_IGNORED = 198
IGNORED = "d77a8979dbc7a15483bc5402aff3d07feebfb00fffce942187638bd8c7feb386"
DIGEST = "29ca0aa58f9110bedf4888f1dcc5893332823fb3e69729a50dfa0d55afae4a92"


def index(rows):
    result = {}
    for line in rows.splitlines():
        task, label, *modules = line.split()
        for name in modules:
            if name in result:
                raise ValueError(f"重复归属 {name}")
            result[name] = (task, label)
    return result


def digest(names):
    return hashlib.sha256(("\n".join(sorted(names)) + "\n").encode()).hexdigest()


def classify(names, samples):
    if digest(names) != DIGEST:
        raise ValueError("原测试名或数量与 UI01 不符。请用同批库测试程序完整列出，含默认跳过项")
    modules = index(MODULES)
    rules = index(ROUTES)
    unseen = set(modules)
    unused = set(rules)
    cases = {}
    for name in sorted(names):
        path, _, case = name.rpartition("::")
        key = path.removeprefix("app::")
        if key not in modules:
            raise ValueError(f"未登记的测试模块 {path}")
        unseen.discard(key)
        hits = [prefix for prefix in rules if case.startswith(prefix)]
        if len(hits) > 1:
            raise ValueError(f"含糊的任务归属 {name}")
        if hits:
            unused.discard(hits[0])
            cases[name] = rules[hits[0]]
        else:
            cases[name] = modules[key]
    if unseen or unused:
        raise ValueError(f"没有实际测试的规则 {sorted(unseen | unused)}")
    check_samples(cases, samples)
    return cases


def resource_samples(cases):
    # 只取四类资源和字段定位本层。子模块另含动画、混音、录制等任务，实际设备试听单列。
    devices = {
        "app::hierarchy_tests::audio::audition_can_stop_switch_cancel_refresh_and_finish_on_device",
        "app::hierarchy_tests::audio::audition_parameters_on_device_stop_with_owner_and_on_exit",
    }
    pattern = r"app::hierarchy_tests::(?:materials|models|scripts|audio|locate)::[^:]+"
    return {name for name in cases if re.fullmatch(pattern, name)} - devices


def check_samples(cases, samples):
    checked = set()
    fields = ("原入口", "来源", "任务编号", "创作任务与预期结果", "读写对象",
              "取消与恢复要求", "原测试", "新入口", "新测试")
    for row in samples:
        test = row.get("原测试")
        if set(row) != set(fields) or not all((row[key] or "").strip() for key in fields):
            raise ValueError(f"原操作抽查列不符或缺项 {test}")
        if test in checked:
            raise ValueError(f"抽查重复 {test}")
        checked.add(test)
        if test not in cases or cases[test][0] != row["任务编号"]:
            raise ValueError(f"与原操作抽查不一致 {test}")
    # 这几组按原模块完整核对，不能用同编号其他操作凑数。纯计时样本留到独占采集。
    groups = ("app::hierarchy_tests::creation::", "app::hierarchy_tests::naming::",
              "app::hierarchy_tests::removal::", "app::hierarchy_tests::parenting::", "app::hierarchy_tests::marquee::",
              "app::hierarchy_tests::search::", "app::editor_city_tests::marquee_")
    required = {name for name in cases if name.startswith(groups)
                and name != "app::hierarchy_tests::search::hierarchy_search_layout_sample"}
    if missing := required - checked:
        raise ValueError(f"遗漏层级或框选操作 {sorted(missing)}")
    if missing := resource_samples(cases) - checked:
        raise ValueError(f"遗漏资源选择或定位操作 {sorted(missing)}")
    # 只核对本层操作。多选下面的事件、动画图与资源子模块按各自创作流程复验。
    pattern = (r"app::(?:hierarchy_tests::(?:mixed|inspector_target|properties|components)"
               r"|inspector::tests(?:::field_details)?)::[^:]+")
    if missing := {name for name in cases if re.fullmatch(pattern, name)} - checked:
        raise ValueError(f"遗漏属性面板或多选操作 {sorted(missing)}")
    review = ("app::hierarchy_tests::runtime_fields::", "app::inspector::compare::tests::",
              "app::inspector::tests::project_parity::project_plugins::")
    required_review = {name for name in cases if name.startswith(review)}
    required_review.update((
        "app::hierarchy_tests::native_play::plugin_inspector_at_three_widths",
        "app::hierarchy_tests::play_diagnostics::untrusted_plugin_explains_how_to_restart_without_granting_access",
    ))
    if missing := required_review - checked:
        raise ValueError(f"遗漏插件或暂停对照操作 {sorted(missing)}")
    prefabs = ("app::hierarchy_tests::apply::", "app::hierarchy_tests::instances::",
               "app::hierarchy_tests::placement::", "app::toolbar::tests::toolbar_prefab_",
               "app::toolbar::tests::structural_apply::")
    if missing := {name for name in cases if name.startswith(prefabs)} - checked:
        raise ValueError(f"遗漏预制体操作 {sorted(missing)}")
    drafts = ("app::hierarchy_tests::unsaved::", "app::hierarchy_tests::projects::copy::",
              "app::hierarchy_tests::project_copy::")
    # 同模块内的游戏导出在 UI22 用独立构建产物验收。
    required_drafts = {name for name in cases if name.startswith(drafts)
                       and not name.startswith("app::hierarchy_tests::project_copy::game_export_")}
    if missing := required_drafts - checked:
        raise ValueError(f"遗漏场景草稿或工程另存操作 {sorted(missing)}")
    projects = {name for name in cases if re.fullmatch(
        r"app::hierarchy_tests::projects::(?:(?:collect|creation|templates|recent|order)::)?[^:]+", name)}
    if missing := projects - checked:
        raise ValueError(f"遗漏工程或场景清单操作 {sorted(missing)}")
    reviews = {name for name in cases if re.fullmatch(
        r"app::hierarchy_tests::(?:changes|registry(?:::removal)?|native_host)::[^:]+", name)}
    if missing := reviews - checked:
        raise ValueError(f"遗漏场景变更或插件操作 {sorted(missing)}")
    native = {name for name in cases if name.startswith("app::hierarchy_tests::native_play::native_plugin_editor_play_")}
    if missing := native - checked:
        raise ValueError(f"遗漏原生插件试玩操作 {sorted(missing)}")
    settings = {name for name, entry in cases.items() if entry[0] == "UI22"}
    if missing := settings - checked:
        raise ValueError(f"遗漏设置或构建操作 {sorted(missing)}")
    diagnostics = ("app::hierarchy_tests::console::", "app::hierarchy_tests::play_diagnostics::",
                   "app::hierarchy_tests::source_jump::", "app::reload_tests::", "app::script_editor::")
    if missing := {name for name in cases if name.startswith(diagnostics)} - checked:
        raise ValueError(f"遗漏日志或脚本诊断操作 {sorted(missing)}")
    if missing := {name for name, entry in cases.items() if entry[0] == "UI23"} - checked:
        raise ValueError(f"遗漏加载、回放或采样操作 {sorted(missing)}")
    if missing := {name for name, entry in cases.items() if entry[0] in ("UI02", "UI16")} - checked:
        raise ValueError(f"遗漏历史、试玩或双视口操作 {sorted(missing)}")
    workspace = {name for name, entry in cases.items() if entry[0] in ("UI09", "UI13", "UI14", "UI15")}
    if missing := workspace - checked:
        raise ValueError(f"遗漏工作区或应用入口操作 {sorted(missing)}")
    if missing := {name for name, entry in cases.items() if entry[0] == "UI17"} - checked:
        raise ValueError(f"遗漏层级、场景或画布操作 {sorted(missing)}")
    if missing := {name for name, entry in cases.items() if entry[0] == "UI18"} - checked:
        raise ValueError(f"遗漏属性、动画或模拟操作 {sorted(missing)}")
    if len(checked - required) < 60:
        raise ValueError("其他原操作抽查不足 60 项")


def report(path):
    # 只接收冻结构建的完整默认输出。显式启用的专项与默认结果分别记账。
    lines = [s for s in path.read_text(encoding="utf-8-sig").splitlines() if s]
    if len(lines) != TOTAL + 2 or lines[0] != f"running {TOTAL} tests":
        raise ValueError("需要一份完整的默认运行日志")
    names = []
    skipped = set()
    summary = (
        rf"test result: ok\. {TOTAL - DEFAULT_IGNORED} passed; 0 failed; "
        rf"{DEFAULT_IGNORED} ignored; 0 measured; 0 filtered out; finished in [0-9]+(?:\.[0-9]+)?s"
    )
    if not re.fullmatch(summary, lines[-1]):
        raise ValueError("默认库测试结果不完整或未通过")
    for line in lines[1:-1]:
        match = re.fullmatch(r"test (\S+) \.\.\. (ok|ignored(?:, .*)?)", line)
        if not match:
            raise ValueError(f"异常测试行 {line}")
        name, status = match.groups()
        names.append(name)
        if status != "ok":
            skipped.add(name)
    if digest(skipped) != IGNORED:
        raise ValueError("默认跳过项与冻结记录不符")
    return names, skipped


def task_names(cases, task, covered=()):
    matches = [name for name, (number, _) in cases.items() if number == task]
    if not matches:
        raise ValueError("此编号没有原检查")
    recorded = {row["原测试"] for row in covered}
    return [name for name in matches if name not in recorded]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--report", type=Path, help="改读默认测试的完整 UTF-8 日志，按任务核对通过与跳过项")
    mode.add_argument("--task", help="只输出此任务的完整测试名，每行一项")
    mode.add_argument("--pending", metavar="TASK", help="只列出此任务在原操作表中尚未登记的原测试名")
    args = parser.parse_args()
    source = Path(__file__).resolve().parents[1] / "evidence/ui02.tsv"
    try:
        if args.report:
            names, skipped = report(args.report)
        else:
            names = [line.strip().removesuffix(": test") for line in sys.stdin if line.strip()]
        with source.open(encoding="utf8", newline="") as table:
            rows = list(csv.DictReader(table, delimiter="\t"))
        cases = classify(names, rows)
        task = args.task if args.pending is None else args.pending
        if task is not None:
            for name in task_names(cases, task, rows if args.pending is not None else ()):
                print(name)
            return
    except (ValueError, OSError) as err:
        parser.error(str(err))
    if args.report:
        total = Counter(task for task, _ in cases.values())
        ignored = Counter(cases[name][0] for name in skipped)
        print("任务\t通过\t默认跳过")
        for task in sorted(total):
            print(f"{task}\t{total[task] - ignored[task]}\t{ignored[task]}")
        print(f"合计\t{len(cases) - len(skipped)}\t{len(skipped)}")
    else:
        for (task, label), count in sorted(Counter(cases.values()).items()):
            print(f"{task}\t{count}\t{label}")
        print(f"列出 {len(cases)} 项原检查，本次只核对清单。")


if __name__ == "__main__":
    main()
