//! 主场景不透明表面函数。先单独验证作者可见的类型，再验证两种真实的组合着色器。
//! 作者源码放在最前面，Naga 的诊断行列因此直接对应文件。

use wgpu::naga::{
    self,
    valid::{Capabilities, ValidationFlags, Validator},
};

const TYPES: &str = include_str!("surface_types.wgsl");
const DEFAULT: &str = include_str!("surface_default.wgsl");
const SELECT: &str = include_str!("surface_select.wgsl");
const INPUT: &str = include_str!("surface_input.wgsl");

pub(crate) struct SurfaceProgram {
    pub(crate) source: String,
    pub(crate) maps: bool,
    pub(crate) instanced: String,
    pub(crate) skinned: String,
}

fn parse(label: &str, text: &str) -> Result<naga::Module, String> {
    let module =
        naga::front::wgsl::parse_str(text).map_err(|e| e.emit_to_string_with_path(text, label))?;
    Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .map_err(|e| e.emit_to_string_with_path(text, label))?;
    Ok(module)
}

// Naga 的一致性分析允许无条件结束整个调用组，不能据此判定作者是否写了 discard。
// 直接查解析后的语句，包括辅助函数与嵌套控制流，避免把注释也当成代码。
fn discard(block: &naga::Block) -> Option<naga::Span> {
    use naga::Statement as S;
    block.span_iter().find_map(|(stmt, span)| match stmt {
        S::Kill => Some(*span),
        S::Block(body) => discard(body),
        S::If { accept, reject, .. } => discard(accept).or_else(|| discard(reject)),
        S::Switch { cases, .. } => cases.iter().find_map(|case| discard(&case.body)),
        S::Loop {
            body, continuing, ..
        } => discard(body).or_else(|| discard(continuing)),
        _ => None,
    })
}

impl SurfaceProgram {
    fn check_function(label: &str, source: &str) -> Result<(), String> {
        let unit = format!("{source}\n{TYPES}");
        let module = parse(label, &unit)?;
        if !module.entry_points.is_empty()
            || !module.global_variables.is_empty()
            || !module.overrides.is_empty()
        {
            return Err(format!(
                "{label} 表面函数不能定义入口、全局变量或编译常量覆盖"
            ));
        }
        let signature = "fn xgc_surface(s: XgcSurface) -> XgcMaterial";
        let Some((handle, function)) = module
            .functions
            .iter()
            .find(|(_, f)| f.name.as_deref() == Some("xgc_surface"))
        else {
            return Err(format!("{label} 缺少 {signature}"));
        };
        let loc = module.functions.get_span(handle).location(&unit);
        let at = format!("{label}:{}:{}", loc.line_number, loc.line_position);
        let type_name = |ty| module.types[ty].name.as_deref();
        if function.arguments.len() != 1
            || type_name(function.arguments[0].ty) != Some("XgcSurface")
            || function.result.as_ref().and_then(|r| type_name(r.ty)) != Some("XgcMaterial")
        {
            return Err(format!("{at} 需要 {signature}"));
        }
        if let Some(span) = module.functions.iter().find_map(|(_, f)| discard(&f.body)) {
            let loc = span.location(&unit);
            return Err(format!(
                "{label}:{}:{} 不透明表面不能 discard，深度和阴影必须一致",
                loc.line_number, loc.line_position
            ));
        }
        Ok(())
    }

    pub(crate) fn compile(label: &str, source: &str) -> Result<Self, String> {
        Self::check_function(label, source)?;
        Self::compose(label, source, SELECT, false)
    }

    pub(crate) fn project(sources: &[(String, String)], maps: bool) -> Result<Self, String> {
        use std::fmt::Write;
        let mut functions = String::new();
        let mut selector = String::from("fn xgc_select_surface(s: XgcSurface, slot: f32) -> XgcMaterial {\nswitch (u32(slot) & 65535u) {\n");
        let mut files = Vec::new();
        for (index, (label, text)) in sources.iter().enumerate() {
            Self::check_function(label, text)?;
            let id = index + 1;
            let name = format!("xgc_project_surface_{id}");
            // 只重命名完整的入口标识符，保留 xgc_surface_noise 等作者辅助函数。
            // 独立校验后再组合，文件之间不能隐式引用彼此的全局声明。
            for token in text.split_inclusive(|c: char| !c.is_alphanumeric() && c != '_') {
                if let Some(tail) = token.strip_prefix("xgc_surface").filter(|tail| {
                    tail.chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric() && c != '_')
                }) {
                    functions.push_str(&name);
                    functions.push_str(tail);
                } else {
                    functions.push_str(token);
                }
            }
            functions.push('\n');
            writeln!(selector, "case {id}u: {{ return {name}(s); }}").unwrap();
            files.push(label.as_str());
        }
        selector.push_str("default: { return s.material; }\n}\n}\n");
        Self::compose(&files.join(" + "), &functions, &selector, maps)
    }

    fn compose(label: &str, source: &str, selector: &str, maps: bool) -> Result<Self, String> {
        let input = if maps {
            crate::surface_maps::declarations() + include_str!("surface_maps.wgsl")
        } else {
            INPUT.to_owned()
        };
        let compose = |builtin: &str| -> Result<String, String> {
            let body = builtin
                .strip_prefix(DEFAULT)
                .and_then(|rest| rest.strip_prefix(SELECT))
                .and_then(|rest| rest.strip_prefix(INPUT))
                .expect("主场景着色器以默认表面函数开头");
            let combined = format!("{source}\n{selector}\n{input}\n{body}");
            parse(label, &combined)?;
            Ok(combined)
        };
        Ok(Self {
            source: source.into(),
            maps,
            instanced: compose(crate::instanced::INSTANCED_WGSL)?,
            skinned: compose(crate::skinned::SKINNED_WGSL)?,
        })
    }
}

/// 打包前以实际渲染入口检查本次即将发布的 WGSL 原文，不创建设备。
pub fn validate_project_surfaces(
    sources: &[(String, String)],
    maps: &xgc_asset::MapCatalog,
) -> Result<(), String> {
    crate::surface_maps::validate(maps)?;
    SurfaceProgram::project(sources, !maps.rows().is_empty()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reject(source: &str) -> String {
        SurfaceProgram::compile("rain.wgsl", source)
            .err()
            .unwrap_or_else(|| panic!("应拒绝不合约的函数 {source}"))
    }

    #[test]
    fn validates_both_real_modules_and_reports_author_line() {
        SurfaceProgram::compile("identity.wgsl", DEFAULT).unwrap();
        let error =
            reject("fn xgc_surface(s: XgcSurface) -> XgcMaterial {\n    return missing;\n}");
        assert!(error.contains("rain.wgsl:2:"), "{error}");
        assert!(reject("").contains("缺少"));
        assert!(reject("fn xgc_surface() -> f32 {return 0.;}").contains("XgcSurface"));
        assert!(
            reject("fn xgc_surface(s: XgcSurface) -> XgcMaterial { return frame.ambient; }")
                .contains("frame")
        );
        // 与引擎内部名字冲突在组合时抓住，不能延迟到绘制。
        let collision = format!("fn fs() {{}}\n{DEFAULT}");
        assert!(reject(&collision).contains("fs"));
    }

    #[test]
    fn author_cannot_add_bindings_entry_points_or_kill_shadow_casters() {
        for prefix in [
            "@group(0) @binding(0) var<uniform> color: vec4<f32>;",
            "var<private> cache: f32;",
            "override count: u32 = 1u;",
            "@fragment fn other() {}",
        ] {
            assert!(reject(&format!("{prefix}\n{DEFAULT}")).contains("不能定义"));
        }
        assert!(reject("fn cut() { discard; } fn xgc_surface(s: XgcSurface) -> XgcMaterial { cut(); return s.material; }").contains("discard"));
        assert!(reject("fn xgc_surface(s: XgcSurface) -> XgcMaterial { if s.uv.x > 0.0 { discard; } return s.material; }").contains("discard"));
        SurfaceProgram::compile("ok.wgsl", &format!("// discard\n{DEFAULT}")).unwrap();
    }
}
