//! 各列按 Language::ALL 排列。语言名始终使用本语言写法。
use crate::Language;
type Words = [&'static str; 6];

// 映射仍按作者的原始名称读写。这里只翻译随引擎示例发布的动作。
const CONTROLS: &[(&str, Words)] = &[
    (
        "Jump",
        ["跳跃", "跳躍", "Jump", "ジャンプ", "점프", "Прыжок"],
    ),
    ("Fire", ["开火", "開火", "Fire", "射撃", "사격", "Выстрел"]),
    ("Aim", ["瞄准", "瞄準", "Aim", "照準", "조준", "Прицел"]),
    (
        "Rescue",
        ["返回", "返回", "Return", "復帰", "복귀", "Возврат"],
    ),
    (
        "Sprint",
        ["冲刺", "衝刺", "Sprint", "ダッシュ", "질주", "Бег"],
    ),
    (
        "Interact",
        [
            "互动",
            "互動",
            "Interact",
            "調べる",
            "상호작용",
            "Взаимодействие",
        ],
    ),
    (
        "Reload",
        [
            "装填",
            "裝填",
            "Reload",
            "リロード",
            "재장전",
            "Перезарядка",
        ],
    ),
    (
        "TogglePause",
        [
            "暂停或继续",
            "暫停或繼續",
            "Pause or resume",
            "一時停止・再開",
            "일시 정지 또는 계속",
            "Пауза или продолжение",
        ],
    ),
    (
        "MoveX",
        [
            "水平移动",
            "水平移動",
            "Horizontal movement",
            "左右移動",
            "좌우 이동",
            "Движение по горизонтали",
        ],
    ),
    (
        "MoveY",
        [
            "前后移动",
            "前後移動",
            "Forward and back",
            "前後移動",
            "앞뒤 이동",
            "Вперёд и назад",
        ],
    ),
    (
        "Lift",
        [
            "升降",
            "升降",
            "Lift",
            "上昇・下降",
            "상하 이동",
            "Подъём и спуск",
        ],
    ),
];
pub fn control(language: Language, name: &str) -> &str {
    CONTROLS
        .iter()
        .find(|(id, _)| *id == name)
        .map_or(name, |(_, words)| language.select(*words))
}
pub const SETTINGS: Words = [
    "游戏设置",
    "遊戲設定",
    "Settings",
    "ゲーム設定",
    "게임 설정",
    "Настройки",
];
pub const LANGUAGE: Words = ["语言", "語言", "Language", "言語", "언어", "Язык"];
pub const VOLUME: Words = [
    "总音量",
    "主音量",
    "Master volume",
    "全体音量",
    "전체 음량",
    "Громкость",
];
pub const QUALITY: Words = ["画质", "畫質", "Graphics", "画質", "화질", "Графика"];
pub const PROJECT: Words = ["默认", "預設", "Default", "標準", "기본", "По умолч."];
pub const LOW: Words = ["低", "低", "Low", "低", "낮음", "Низкая"];
pub const MEDIUM: Words = ["中", "中", "Medium", "中", "중간", "Средняя"];
pub const HIGH: Words = ["高", "高", "High", "高", "높음", "Высокая"];
pub const KEYS: Words = [
    "键盘绑定",
    "鍵盤綁定",
    "Keyboard",
    "キー設定",
    "키 설정",
    "Клавиши",
];
pub const PAD: Words = [
    "手柄",
    "手把",
    "Controller",
    "パッド",
    "XInput 버튼",
    "Геймпад",
];
pub const NO_PAD: Words = [
    "未检测到手柄",
    "未找到手把",
    "No controller detected",
    "パッドがありません",
    "XInput 입력 없음",
    "Геймпад не найден",
];
pub const PRESS_PAD: Words = [
    "请按手柄按钮",
    "請按手把按鈕",
    "Press a button",
    "ボタンを押す",
    "버튼 입력",
    "Нажмите кнопку",
];
pub const PAD_HINT: Words = [
    "点击绑定后按手柄按钮，按 Esc 取消",
    "點選綁定後按手把按鈕，按 Esc 取消",
    "Select a binding and press a controller button. Esc cancels.",
    "変更するボタンを選び、パッドのボタンを押す。Esc で中止",
    "버튼 설정 후 입력. Esc로 취소",
    "Выберите действие и нажмите кнопку геймпада. Esc — отмена",
];
pub const RESET_PAD: Words = [
    "恢复手柄",
    "還原手把",
    "Reset controller",
    "パッドを戻す",
    "버튼 초기화",
    "Сброс кнопок",
];
pub const PRESS: Words = [
    "请按新键",
    "請按新鍵",
    "Press a key",
    "キーを押す",
    "키 입력",
    "Нажмите клавишу",
];
pub const CANCEL: Words = ["取消", "取消", "Cancel", "キャンセル", "취소", "Отмена"];
pub const GENERAL: Words = ["常规", "一般", "General", "一般", "일반", "Основные"];
pub const RESET_KEYS: Words = [
    "恢复键位",
    "還原鍵位",
    "Reset keys",
    "キーを戻す",
    "키 초기화",
    "Сброс клавиш",
];
pub const RESET_ONE: Words = ["还原", "還原", "Revert", "戻す", "복원", "Вернуть"];
pub const SCOPE: Words = [
    "全部重置会恢复语言、音量、画质和键位。保存后生效。",
    "全部重設會還原語言、音量、畫質和鍵位。儲存後生效。",
    "Reset all restores language, volume, graphics and keys on save.",
    "すべてリセットすると言語・音量・画質・キーが保存時に初期設定に戻ります。",
    "모두 초기화하면 저장 시 언어, 음량, 화질과 키가 기본값으로 돌아갑니다.",
    "Полный сброс вернёт язык, громкость, графику и клавиши к исходным значениям после сохранения.",
];
pub const KEY_SCOPE: Words = [
    "只恢复键位。鼠标、组合键和备用键保留。",
    "只還原鍵位。滑鼠、組合鍵和備用鍵保留。",
    "Reset keys restores primary keys only. Mouse, chords and alternate keys stay in place.",
    "主キーだけを戻します。マウス・組み合わせ・予備キーは維持されます。",
    "기본 키만 초기화합니다. 마우스, 조합 키, 보조 키는 유지됩니다.",
    "Сброс клавиш вернёт только основные клавиши. Мышь, сочетания и запасные клавиши сохранятся.",
];
pub const RESET: Words = [
    "全部重置",
    "全部重設",
    "Reset all",
    "すべてリセット",
    "모두 초기화",
    "Полный сброс",
];
pub const APPLY: Words = ["保存", "儲存", "Save", "保存", "저장", "Сохранить"];
pub const BROKEN: Words = [
    "无法读取设置，已使用默认值。",
    "無法讀取設定，已使用預設值。",
    "Could not read settings. Using defaults.",
    "設定を読み込めないため、初期設定を使用します。",
    "설정을 읽을 수 없어 기본값을 사용합니다.",
    "Не удалось загрузить настройки. Применены стандартные.",
];
pub const FAILED: Words = [
    "未保存，请检查用户目录的写入权限。",
    "未儲存，請檢查使用者目錄的寫入權限。",
    "Could not save. Check access to your user folder.",
    "保存できません。ユーザーフォルダーの権限を確認してください。",
    "저장할 수 없습니다. 사용자 폴더 권한을 확인하세요.",
    "Не удалось сохранить. Проверьте права на запись в папку.",
];
pub const HINT: Words = [
    "点击按键重新绑定，可用 Ctrl / Alt / Shift，按 Esc 取消",
    "點選按鍵重新綁定，可用 Ctrl / Alt / Shift，按 Esc 取消",
    "Select a key and press a new key or Ctrl / Alt / Shift combination. Esc cancels.",
    "キーを選んで変更。Ctrl / Alt / Shift も使用可能。Esc で中止",
    "키를 눌러 변경 (Ctrl / Alt / Shift). Esc로 취소",
    "Выберите клавишу. Можно добавить Ctrl / Alt / Shift. Esc — отмена",
];
pub const SHARED: Words = [
    "多个操作共用此键",
    "多個操作共用此鍵",
    "Shared by multiple controls",
    "複数の操作に割り当て済み",
    "여러 동작에 할당된 키",
    "Клавиша назначена нескольким действиям",
];
pub const SCENE: Words = ["场景", "場景", "Scene", "シーン", "장면", "Сцена"];
pub const FRAMES: Words = ["帧", "幀", "Frames", "フレーム", "프레임", "Кадры"];
pub const ENTITIES: Words = [
    "实体",
    "實體",
    "Entities",
    "エンティティ",
    "엔티티",
    "Объекты",
];
pub const SAVED: Words = [
    "进度已保存",
    "進度已儲存",
    "Progress saved",
    "進行状況を保存しました",
    "진행 상황 저장 완료",
    "Прогресс сохранён",
];
pub const UNSAVED: Words = [
    "进度未保存",
    "進度未儲存",
    "Progress not saved",
    "進行状況を保存できませんでした",
    "진행 상황 저장 실패",
    "Прогресс не сохранён",
];
pub const AGAIN_FAILED: Words = [
    "重试后仍无法保存",
    "重試後仍無法儲存",
    "Still unable to save",
    "再試行しても保存できませんでした",
    "다시 시도했지만 저장하지 못했습니다",
    "Повторная попытка не удалась",
];
pub const CHECK_STORAGE: Words = [
    "请检查磁盘空间和写入权限。退出游戏会丢失未保存的进度。",
    "請檢查磁碟空間與寫入權限。離開遊戲會遺失未儲存的進度。",
    "Check disk space and write permissions. Quitting will lose unsaved progress.",
    "空き容量と書き込み権限を確認してください。ゲームを終了すると、未保存の進行状況は失われます。",
    "디스크 여유 공간과 쓰기 권한을 확인하세요. 게임을 종료하면 저장하지 않은 진행 상황이 사라집니다.",
    "Проверьте свободное место на диске и права на запись. При выходе несохранённый прогресс будет потерян.",
];
pub const RETRY: Words = [
    "重试保存",
    "重試儲存",
    "Retry save",
    "保存を再試行",
    "다시 저장",
    "Повторить",
];
pub const SKIP_SAVE: Words = [
    "不保存，继续游戏",
    "不儲存，繼續遊戲",
    "Continue without saving",
    "保存せずに続ける",
    "저장하지 않고 계속",
    "Продолжить без сохранения",
];
pub const SAVE_AND_QUIT: Words = [
    "保存并退出",
    "儲存並離開",
    "Save and quit",
    "保存して終了",
    "저장 후 종료",
    "Сохранить и выйти",
];
pub const CANCEL_QUIT: Words = [
    "取消退出",
    "取消離開",
    "Cancel quitting",
    "終了をキャンセル",
    "종료 취소",
    "Отменить выход",
];
pub const QUIT_UNSAVED: Words = [
    "不保存，退出游戏",
    "不儲存，離開遊戲",
    "Quit without saving",
    "保存せずに終了",
    "저장하지 않고 종료",
    "Выйти без сохранения",
];

pub fn saved_label(language: Language) -> &'static str {
    language.select(SAVED)
}
pub fn settings_warning(language: Language) -> &'static str {
    language.select(BROKEN)
}
pub fn player_status(
    language: Language,
    scene: Option<&str>,
    frames: u64,
    entities: usize,
) -> String {
    let scene = scene.map_or_else(String::new, |s| {
        format!("{} {s}    ", language.select(SCENE))
    });
    format!(
        "{scene}{} {frames}    {} {entities}",
        language.select(FRAMES),
        language.select(ENTITIES)
    )
}

#[cfg(all(test, feature = "editor-window"))]
mod tests {
    use super::*;
    #[test]
    fn dawnline_controls_have_translated_labels() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../projects/Dawnline/input.ron");
        let input = xgc_sim::InputMap::parse_ron(&std::fs::read_to_string(path).unwrap()).unwrap();
        for name in input.actions.keys().chain(input.axes.keys()) {
            assert!(
                CONTROLS.iter().any(|(key, _)| *key == name),
                "{name} 缺少动作名翻译"
            );
            for lang in Language::ALL {
                assert!(!control(lang, name).is_empty());
            }
        }
    }

    #[test]
    fn six_languages_have_complete_menu_glyphs() {
        check_menu(crate::window::install_fonts);
    }

    #[test]
    fn portable_menu_without_system_fonts() {
        check_menu(|ctx| crate::window::install_window_fonts(ctx, []));
    }

    fn check_menu(install: impl FnOnce(&egui::Context)) {
        let ctx = egui::Context::default();
        install(&ctx);
        let _ = ctx.run(Default::default(), |ctx| {
            for lang in Language::ALL {
                let mut all = vec![lang.native_name()];
                all.extend(CONTROLS.iter().map(|(_, words)| lang.select(*words)));
                for row in [
                    SETTINGS,
                    LANGUAGE,
                    VOLUME,
                    QUALITY,
                    PROJECT,
                    LOW,
                    MEDIUM,
                    HIGH,
                    KEYS,
                    PAD,
                    PRESS_PAD,
                    NO_PAD,
                    PAD_HINT,
                    RESET_PAD,
                    PRESS,
                    CANCEL,
                    GENERAL,
                    RESET_KEYS,
                    RESET_ONE,
                    SCOPE,
                    KEY_SCOPE,
                    RESET,
                    APPLY,
                    BROKEN,
                    FAILED,
                    HINT,
                    SHARED,
                    SCENE,
                    FRAMES,
                    ENTITIES,
                    SAVED,
                    UNSAVED,
                    AGAIN_FAILED,
                    CHECK_STORAGE,
                    RETRY,
                    SKIP_SAVE,
                    SAVE_AND_QUIT,
                    CANCEL_QUIT,
                    QUIT_UNSAVED,
                ] {
                    let text = lang.select(row);
                    assert!(!text.is_empty());
                    all.push(text);
                }
                let id = egui::FontId::proportional(15.);
                ctx.fonts(|fonts| {
                    for text in all {
                        for c in text.chars() {
                            assert!(fonts.has_glyph(&id, c), "{} 缺少字符 {c}", lang.code());
                        }
                    }
                });
            }
        });
    }
}
