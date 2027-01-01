//! 按 Naga 已解析的声明和调用点命名项目内函数。保留字段、局部变量和注释原文。
use super::naga;

type Call = (naga::Handle<naga::Function>, naga::Span);

#[derive(Default)]
pub(super) struct Functions {
    calls: Vec<Call>,
}

impl Functions {
    // 不透明表面在任一嵌套语句中丢弃像素都会与深度和投影分叉。
    // 在同一次遍历中收集有返回值的调用和独立调用，不把构造函数或内置函数算进来。
    pub(super) fn inspect(&mut self, block: &naga::Block) -> Option<naga::Span> {
        use naga::Statement as S;
        block.span_iter().find_map(|(stmt, span)| match stmt {
            S::Kill => Some(*span),
            S::Block(body) => self.inspect(body),
            S::If { accept, reject, .. } => self.inspect(accept).or_else(|| self.inspect(reject)),
            S::Switch { cases, .. } => cases.iter().find_map(|case| self.inspect(&case.body)),
            S::Loop {
                body, continuing, ..
            } => self.inspect(body).or_else(|| self.inspect(continuing)),
            S::Call { function, .. } => {
                self.calls.push((*function, *span));
                None
            }
            _ => None,
        })
    }

    pub(super) fn append(
        &self,
        output: &mut String,
        source: &str,
        module: &naga::Module,
        slot: usize,
    ) -> Result<(), String> {
        let mut edits = Vec::new();
        let mut names = vec![None; module.functions.len()];
        for (handle, function) in module.functions.iter() {
            let range = module
                .functions
                .get_span(handle)
                .to_range()
                .ok_or("缺少函数范围")?;
            // 公用 XgcSurface 定义和 xgc_world_uv 追加在作者源码之后。
            if range.start >= source.len() {
                continue;
            }
            let name = function.name.as_deref().ok_or("缺少函数名")?;
            let declaration = source.get(range.clone()).ok_or("声明超出作者源码")?;
            let offset =
                name_offset(declaration, name).ok_or_else(|| format!("找不到函数声明 {name}"))?;
            let local = if name == "xgc_surface" {
                format!("xgc_project_surface_{slot}")
            } else {
                format!("xgc_project_helper_{slot}_{name}")
            };
            names[handle.index()] = Some((name, local));
            edits.push((range.start + offset, handle));
        }
        for &(handle, span) in &self.calls {
            if names[handle.index()].is_some() {
                let at = span.to_range().ok_or("缺少调用范围")?.start;
                edits.push((at, handle));
            }
        }
        // 嵌套调用的 IR 顺序与文本相反。按起点拼接一次，避免覆盖外层调用的实参。
        edits.sort_unstable_by_key(|&(at, _)| at);
        let mut cursor = 0;
        for (at, handle) in edits {
            let (name, local) = names[handle.index()].as_ref().expect("只改写作者函数");
            let prefix = source.get(cursor..at).ok_or("函数位置交叠")?;
            if !source[at..].starts_with(name) {
                return Err(format!("调用位置与函数名 {name} 不符"));
            }
            output.push_str(prefix);
            output.push_str(local);
            cursor = at + name.len();
        }
        output.push_str(&source[cursor..]);
        Ok(())
    }
}

// 函数范围包含 fn 关键字。只越过关键字与名称之间的空白和两种 WGSL 注释。
fn name_offset(declaration: &str, name: &str) -> Option<usize> {
    let mut rest = declaration.strip_prefix("fn")?;
    loop {
        rest = rest.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '\u{200e}' | '\u{200f}')
        });
        if let Some(line) = rest.strip_prefix("//") {
            let end = line.find(['\n', '\r', '\x0b', '\x0c', '\u{85}', '\u{2028}', '\u{2029}'])?;
            rest = &line[end..];
        } else if let Some(mut block) = rest.strip_prefix("/*") {
            let mut depth = 1;
            while depth > 0 {
                block = &block[block.find(['/', '*'])?..];
                if let Some(tail) = block.strip_prefix("/*") {
                    depth += 1;
                    block = tail;
                } else if let Some(tail) = block.strip_prefix("*/") {
                    depth -= 1;
                    block = tail;
                } else {
                    block = &block[1..];
                }
            }
            rest = block;
        } else {
            return rest
                .starts_with(name)
                .then_some(declaration.len() - rest.len());
        }
    }
}
