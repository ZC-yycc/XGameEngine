//! 物理行号和查找位置始终指向磁盘原文。只在显示宽度改变时重排，多字节字符不能从中间切开。
use super::{egui, status, RichText, ScriptPreview, Ui, AXES, FIELD, INK, MUTED};
use crate::app::theme::{search, tool, Icon, BLUE, GOLD};

#[derive(Default)]
pub(in crate::app::resource_picker) struct Reader {
    width: usize,
    rows: Vec<Row>,
    query: String,
    // 每个命中行保留第一个匹配的原始字节位置，重新停靠后也能找到长行末尾。
    hits: Vec<(usize, usize)>,
    current: usize,
}

struct Row {
    line: usize,
    offset: usize,
}

fn code(script: &ScriptPreview, line: usize) -> &str {
    let end = script
        .lines
        .get(line + 1)
        .copied()
        .unwrap_or(script.source.len());
    script.source[script.lines[line]..end].trim_end_matches(['\n', '\r'])
}

impl Reader {
    fn find(&mut self, script: &ScriptPreview) {
        self.current = 0;
        self.hits.clear();
        let query = self.query.to_lowercase();
        if query.is_empty() {
            return;
        }
        for line in 0..script.lines.len() {
            let text = code(script, line);
            if let Some(at) = text.to_lowercase().find(&query) {
                // 大小写折叠能改变字符的字节数，不能直接把小写串下标用于原文。
                let mut pos = 0;
                let mut start = 0;
                for (byte, ch) in text.char_indices() {
                    pos += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                    if pos > at {
                        start = byte;
                        break;
                    }
                }
                self.hits.push((line, script.lines[line] + start));
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui, script: &ScriptPreview) -> bool {
        let mut reveal = false;
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 256.).clamp(125., 430.);
            let response = ui
                .allocate_ui(egui::vec2(width, 25.), |ui| {
                    search(ui, &mut self.query, "Find in source")
                })
                .inner;
            if response.changed() {
                self.find(script);
                reveal = true;
            }
            let n = self.hits.len();
            if n == 0 {
                ui.colored_label(
                    MUTED,
                    if self.query.is_empty() {
                        "Enter / Shift+Enter"
                    } else {
                        "No matches"
                    },
                );
                return;
            }
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let backwards = enter && ui.input(|i| i.modifiers.shift);
            if ui.button("Previous").clicked() || backwards {
                self.current = (self.current + n - 1) % n;
                reveal = true;
            }
            if ui.button("Next").clicked() || (enter && !backwards) {
                self.current = (self.current + 1) % n;
                reveal = true;
            }
            if enter {
                response.request_focus();
            }
            ui.label(format!("{} / {n}", self.current + 1))
                .on_hover_text("Matching lines");
            ui.colored_label(GOLD, format!("Line {}", self.hits[self.current].0 + 1));
        });
        reveal
    }

    fn reflow(&mut self, ui: &Ui, script: &ScriptPreview, width: usize) {
        self.width = width;
        self.rows.clear();
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        ui.fonts(|fonts| {
            for (line, &start) in script.lines.iter().enumerate() {
                self.rows.push(Row {
                    line,
                    offset: start,
                });
                let text = code(script, line);
                // 短行直接沿用原始偏移。长行沿用 egui 的字形、换行和 CJK 断行规则。
                if !text.contains('\t') && text.len() as f32 * font.size * 1.5 < width as f32 {
                    continue;
                }
                let layout = fonts.layout(text.to_owned(), font.clone(), INK, width as f32);
                let mut chars = text.char_indices();
                for row in layout.rows.iter().take(layout.rows.len().saturating_sub(1)) {
                    if let Some((byte, c)) = chars.nth(row.glyphs.len().saturating_sub(1)) {
                        self.rows.push(Row {
                            line,
                            offset: start + byte + c.len_utf8(),
                        });
                    }
                }
            }
        });
    }

    pub(in crate::app::resource_picker) fn draw(
        &mut self,
        ui: &mut Ui,
        path: &str,
        script: &ScriptPreview,
    ) -> (bool, bool) {
        let mut back = false;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            back = tool(ui, Icon::Close, "Back to preview", BLUE, false).clicked();
            refresh = tool(ui, Icon::Refresh, "Refresh", INK, false).clicked();
            if tool(ui, Icon::File, "Copy source", INK, false).clicked() {
                ui.ctx().copy_text(script.source.clone());
            }
            ui.colored_label(MUTED, "Read only");
        });
        ui.add(egui::Label::new(RichText::new(path).strong()).truncate())
            .on_hover_text(path);
        let error = status(ui, script);
        let mut reveal = self.controls(ui, script);
        let active = self.hits.get(self.current).copied();
        egui::Frame::none()
            .fill(FIELD)
            .inner_margin(5.)
            .show(ui, |ui| {
                let height = ui.text_style_height(&egui::TextStyle::Monospace).ceil();
                ui.spacing_mut().interact_size.y = height;
                ui.spacing_mut().item_spacing.y = 2.;
                let digits = script.lines.len().to_string().len().max(3);
                let margin = ui
                    .fonts(|f| f.glyph_width(&egui::TextStyle::Monospace.resolve(ui.style()), '0'))
                    * digits as f32;
                let width = (ui.available_width() - margin - ui.spacing().item_spacing.x - 22.)
                    .max(30.)
                    .floor() as usize;
                if width != self.width {
                    self.reflow(ui, script, width);
                    reveal = true;
                }
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("read-script", path))
                    .auto_shrink([false, false])
                    .min_scrolled_height(height);
                let focus = active
                    .map(|(_, offset)| offset)
                    .or_else(|| error.and_then(|n| script.lines.get(n.saturating_sub(1)).copied()));
                if reveal {
                    let index = focus.map_or(0, |p| {
                        self.rows
                            .partition_point(|r| r.offset <= p)
                            .saturating_sub(1)
                    });
                    let shown = (ui.available_height() / (height + 2.)).floor().max(1.) as usize;
                    // 停靠切换的首帧也要填满视区，不能等滚动组件下一帧纠正越界偏移。
                    let offset = index.saturating_sub((shown / 2).min(3)) as f32 * (height + 2.);
                    let max = (self.rows.len() as f32 * (height + 2.) - 2. - ui.available_height())
                        .max(0.);
                    scroll = scroll.vertical_scroll_offset(offset.min(max));
                }
                scroll.show_rows(ui, height, self.rows.len(), |ui, range| {
                    for i in range {
                        let row = &self.rows[i];
                        let end = self
                            .rows
                            .get(i + 1)
                            .map_or(script.source.len(), |r| r.offset);
                        let code = script.source[row.offset..end].trim_end_matches(['\r', '\n']);
                        let number = row.line + 1;
                        let selected = active.is_some_and(|(line, _)| line == row.line);
                        let color = if error == Some(number) {
                            AXES[0]
                        } else if selected {
                            GOLD
                        } else {
                            INK
                        };
                        let first = script.lines[row.line] == row.offset;
                        let label = if first {
                            format!("{number:>digits$}")
                        } else {
                            " ".repeat(digits)
                        };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(label).monospace().color(if color == INK {
                                MUTED
                            } else {
                                color
                            }));
                            ui.add(
                                egui::Label::new(RichText::new(code).monospace().color(color))
                                    .extend(),
                            );
                        });
                    }
                });
            });
        (back, refresh)
    }
}
