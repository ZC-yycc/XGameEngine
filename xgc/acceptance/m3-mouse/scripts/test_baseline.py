"""只改内存中的抽查表，验证同任务错换、缺列与重名不能冒充已覆盖。"""
import csv
import unittest
from pathlib import Path

from list_baseline import check_samples, task_names

TABLE = Path(__file__).resolve().parents[1] / "evidence/ui02.tsv"


class BaselineSamples(unittest.TestCase):
    def setUp(self):
        with TABLE.open(encoding="utf8", newline="") as source:
            self.rows = list(csv.DictReader(source, delimiter="\t"))
        # 模块与 914 个原名另由冻结程序校验，这里只检验变造操作清单时能否被拦截。
        self.cases = {r["原测试"]: (r["任务编号"], "") for r in self.rows}
        check_samples(self.cases, self.rows)

    def test_rejects_missing_project_or_scene_operation(self):
        for name in ("new_project_controls_reach_lua_and_follow_author_edits",
                     "template_first_frames_at_three_sizes", "collect_level_at_three_widths",
                     "project_folder_review_three_sizes", "recent_sources_three_sizes",
                     "unindexed_startup_remains_in_the_package"):
            with self.subTest(name=name):
                reduced = [row for row in self.rows if not row["原测试"].endswith("::" + name)]
                with self.assertRaisesRegex(ValueError, "遗漏工程或场景清单操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_replacement_in_the_same_task(self):
        for name in ("marquee_uses_the_release_point_before_later_hover",
                     "hierarchy_reparent_at_three_widths",
                     "selection_clipboard_duplicate_preserves_an_external_parent",
                     "add_model_rechecks_file_before_claiming_id_and_saves_guid",
                     "hierarchy_naming_enter_keeps_final_text_event_in_the_same_frame",
                     "hierarchy_removal_review_scroll_reaches_the_last_hidden_child",
                     "keyboard_search_never_commits_a_context_row_or_a_partial_id",
                     "marquee_s6_full_and_half_city"):
            with self.subTest(name=name):
                rows = [r.copy() for r in self.rows]
                item = next(r for r in rows if r["原测试"].endswith("::" + name))
                other = "app::another_case"
                item["原测试"] = other
                cases = {**self.cases, other: (item["任务编号"], "")}
                with self.assertRaisesRegex(ValueError, "遗漏层级或框选操作"):
                    check_samples(cases, rows)

    def test_rejects_missing_resource_or_location(self):
        for name in ("xgame_audio_picker_at_three_widths", "xgame_picker_at_three_widths",
                     "xgame_model_picker_at_three_widths", "xgame_script_picker_at_three_widths",
                     "inspector_locate_two_pointer_releases_in_one_render_frame"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                with self.assertRaisesRegex(ValueError, "遗漏资源选择或定位操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_inspector_operation(self):
        for name in ("component_search_adds_once_and_reveals_the_result",
                     "inspector_map_edits_escaped_key_and_adds_or_removes_entries",
                     "inspector_method_arguments_stay_local_until_run",
                     "inspector_target_at_three_widths", "property_panel_at_three_widths",
                     "stale_prefab_field_preview_cannot_apply_unseen_values",
                     "inspector_mixed_keyboard_adjusts_one_axis_and_keeps_other_coordinates"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                with self.assertRaisesRegex(ValueError, "遗漏属性面板或多选操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_review_operation(self):
        for name in ("plugin_inspector_at_three_widths",
                     "untrusted_plugin_explains_how_to_restart_without_granting_access",
                     "plugin_source_uses_owning_declaration_and_refresh_checks_the_whole_project",
                     "runtime_fields_keep_map_keys_distinct_from_list_and_variant_paths",
                     "runtime_fields_reject_same_number_in_another_scene"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                with self.assertRaisesRegex(ValueError, "遗漏插件或暂停对照操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_prefab_operation(self):
        for name in ("variant_event_at_three_widths", "variant_graph_preview_stops_conflict_before_confirm",
                     "variant_lod_preview_shows_binding_before_commit", "instance_source_at_three_widths",
                     "precise_manual_source_cannot_be_replaced_before_commit",
                     "toolbar_prefab_revert_native_project", "toolbar_structural_apply_native_project"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏预制体操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_draft_operation(self):
        for name in ("leave_review_recovery_windows_at_three_widths", "closing_during_play_saves_the_edit_world_only_after_confirmation",
                     "first_save_revalidates_project_destination_before_writing_a_standalone_draft",
                     "inventory_matches_exact_saved_bytes_and_excludes_user_data",
                     "invalid_destinations_and_a_broken_second_scene_leave_no_partial_copy", "copy_xgame_at_three_widths"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏场景草稿或工程另存操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_scene_change_or_plugin_operation(self):
        for name in ("scene_changes_focus_clear_keeps_the_reviewed_object",
                     "native_host_direct_imports_and_entry_at_three_widths",
                     "native_registry_target_three_widths", "native_removal_usage_at_three_widths"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏场景变更或插件操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_native_play_operation(self):
        for name in ("matches_player", "scene_transition", "panel_screenshots"):
            with self.subTest(name=name):
                suffix = "::native_plugin_editor_play_" + name
                reduced = [r for r in self.rows if not r["原测试"].endswith(suffix)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏原生插件试玩操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_settings_inputs_and_builds(self):
        for name in ("personal_tools_at_three_widths", "project_settings_at_three_widths",
                     "input_author_new_axis_works_after_project_reload",
                     "controller_monitor_displays_measured_values_and_clears_them_on_disconnect",
                     "build_profiles_real_check_launch_failure_and_rebuild"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏设置或构建操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_diagnostics_across_tasks(self):
        for name in ("console_at_three_widths", "duplicate_script_slots_keep_their_own_location",
                     "recovery_clear_does_not_hide_a_failed_reload",
                     "source_jump_sends_one_unicode_path_only_after_explicit_click",
                     "missing_clip_opens_the_original_field_only_after_stop",
                     "relative_script_uses_an_absolute_argument_and_location",
                     "playing_editor_reloads_changed_scripts_between_steps"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏日志或脚本诊断操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_loading_replay_and_profile(self):
        for name in ("loading_cache_drops_old_scene_even_when_maximized",
                     "replay_report_headless_script_and_scene_repeat",
                     "profile_device_fixed_camera_cost", "profile_steps_cost_and_same_world",
                     "profile_display_compare_with_missing_outputs",
                     "profile_archive_open_preserves_originating_view_after_failure",
                     "profile_range_zoom_keeps_selection_and_resets_at_edges"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏加载、回放或采样操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_history_clock_and_view_checks(self):
        for name in ("failed_component_edits_and_empty_checkpoints_preserve_redo",
                     "submitting_audio_delivers_each_catch_up_step_in_order",
                     "toolbar_controls_drive_the_play_clock",
                     "dock_edges_game_pixels_and_focus_after_dragging_titles",
                     "light_check_lighting_invalidates_camera_picture_without_entity_edit",
                     "game_view_cost", "game_window_matches_player_and_restores_edit_state"):
            with self.subTest(name=name):
                reduced = [r for r in self.rows if not r["原测试"].endswith("::" + name)]
                self.assertEqual(len(reduced), len(self.rows) - 1)
                with self.assertRaisesRegex(ValueError, "遗漏历史、试玩或双视口操作"):
                    check_samples(self.cases, reduced)

    def test_rejects_missing_workspace_operations(self):
        # 同一任务的其他窗口不能替代被删的行为，连已先行核对的常驻面板也要检查。
        for item in self.rows:
            if item["任务编号"] not in ("UI09", "UI13", "UI14", "UI15"):
                continue
            with self.subTest(name=item["原测试"]):
                with self.assertRaisesRegex(ValueError, "遗漏工作区或应用入口操作"):
                    check_samples(self.cases, [r for r in self.rows if r is not item])

    def test_pending_separates_an_empty_list_from_an_unknown_task(self):
        names = task_names(self.cases, "UI17")
        self.assertEqual(task_names(self.cases, "UI17", self.rows), [])
        remaining = [r for r in self.rows if r["原测试"] not in names[:2]]
        self.assertEqual(task_names(self.cases, "UI17", remaining), names[:2])
        self.assertEqual(task_names(self.cases, "UI14", remaining), [])
        with self.assertRaisesRegex(ValueError, "此编号没有原检查"):
            task_names(self.cases, "UI00", self.rows)

    def test_rejects_missing_scene_or_inspector_operations(self):
        # 场景操作与属性事务分别核对。不能用另一条同类记录补数。
        for item in self.rows:
            if item["任务编号"] in ("UI17", "UI18"):
                with self.subTest(name=item["原测试"]):
                    with self.assertRaisesRegex(ValueError, "遗漏"):
                        check_samples(self.cases, [r for r in self.rows if r is not item])

    def test_rejects_missing_requirement_or_extra_column(self):
        for key, value in [("取消与恢复要求", "  "), ("新测试", None), (None, ["多余列"])]:
            with self.subTest(key=key):
                bad = {**self.rows[0], key: value}
                with self.assertRaisesRegex(ValueError, "列不符或缺项"):
                    check_samples(self.cases, [bad, *self.rows[1:]])

    def test_rejects_duplicate_and_reassigned_case(self):
        with self.assertRaisesRegex(ValueError, "抽查重复"):
            check_samples(self.cases, [*self.rows, self.rows[0]])
        self.rows[0]["任务编号"] = "UI00"
        with self.assertRaisesRegex(ValueError, "与原操作抽查不一致"):
            check_samples(self.cases, self.rows)


if __name__ == "__main__":
    unittest.main()
