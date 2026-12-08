//! 一次性行为附件映射，只在离线迁移中认识旧注册名和字段编码。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Seek, Write};
use std::marker::PhantomData;
use std::path::Path;

use serde::de::{EnumAccess, IgnoredAny, MapAccess, VariantAccess, Visitor};
use serde::{Deserialize, Deserializer};
use xgc_base::path::normalize_project_relative;
use xgc_store::{audit_native_plugin_files, NativePluginDeclaration, VerifiedNativePlugin};
use xgc_world::{ComponentData, ComponentId, ProjectComponents, Value};

/// v6 世界和 v6/v7 预制体的旧附件 ID。当前世界不再注册这个类型。
pub const INACTIVE_PLUGIN_COMPONENT: ComponentId = ComponentId(0x0801);

/// 旧 RON 的带标签字段集合。保留标签是为了在迁移时拒绝同形的 F64 或整数。
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct SourcePluginFields(UniqueFields<SourceField>);

#[derive(Debug)]
enum SourceField {
    F32(f32),
    Other,
}

impl<'de> Deserialize<'de> for SourceField {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        enum Tag {
            F32,
            #[serde(other)]
            Other,
        }
        struct FieldVisitor;
        impl<'de> Visitor<'de> for FieldVisitor {
            type Value = SourceField;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("旧 Rust 组件的带标签字段值")
            }

            fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Self::Value, A::Error> {
                let (tag, payload) = data.variant::<Tag>()?;
                match tag {
                    Tag::F32 => payload.newtype_variant().map(SourceField::F32),
                    Tag::Other => {
                        payload.newtype_variant::<IgnoredAny>()?;
                        Ok(SourceField::Other)
                    }
                }
            }
        }
        deserializer.deserialize_enum("FieldValue", &["F32"], FieldVisitor)
    }
}

#[derive(Debug)]
struct UniqueFields<T>(BTreeMap<String, T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for UniqueFields<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FieldsVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for FieldsVisitor<T> {
            type Value = UniqueFields<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("没有重复名称的旧组件字段表")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut result = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, T>()? {
                    if result.contains_key(&key) {
                        return Err(serde::de::Error::custom(format!("重复字段 {key:?}")));
                    }
                    result.insert(key, value);
                }
                Ok(UniqueFields(result))
            }
        }
        deserializer.deserialize_map(FieldsVisitor(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapFile {
    format_version: u32,
    native_plugins: Vec<NativePluginDeclaration>,
    components: Vec<Mapping>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    registered_name: String,
    component: String,
    fields: Vec<FieldMapping>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FieldMapping {
    from: String,
    to: String,
}

struct Target {
    component: ComponentId,
    fields: BTreeMap<String, String>,
}

/// 已校验的迁移规则和文件句柄。校验不提供任何加载原生代码的授权。
pub struct PluginMigration {
    declarations: Vec<NativePluginDeclaration>,
    components: ProjectComponents,
    files: Vec<VerifiedNativePlugin>,
    targets: BTreeMap<String, Target>,
}

impl PluginMigration {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::read(path)
            .map_err(|error| format!("[MIGRATE.PLUGIN_MAP] {}：{error}", path.display()))
    }

    fn read(path: &Path) -> Result<Self, String> {
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        let root = path.parent().ok_or("插件映射没有父目录")?;
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        let MapFile {
            format_version,
            mut native_plugins,
            components: mappings,
        } = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        if format_version != 1 || native_plugins.is_empty() || mappings.is_empty() {
            return Err("需要版本 1、至少一个插件和一条组件映射".into());
        }
        for declaration in &mut native_plugins {
            for relative in [&mut declaration.metadata, &mut declaration.library] {
                *relative =
                    normalize_project_relative(relative).map_err(|error| error.to_string())?;
            }
        }
        let (components, files) =
            audit_native_plugin_files(root, &native_plugins).map_err(|error| error.to_string())?;
        let mut targets = BTreeMap::new();
        for Mapping {
            registered_name,
            component,
            fields,
        } in mappings
        {
            if registered_name.trim().is_empty() || targets.contains_key(&registered_name) {
                return Err(format!("旧注册名为空或重复：{registered_name:?}"));
            }
            let schema = components
                .registry()
                .f32_schemas()
                .find(|schema| schema.name == component)
                .ok_or_else(|| format!("{registered_name} 的目标组件未声明：{component}"))?;
            let mut from = BTreeMap::new();
            let mut to = BTreeSet::new();
            for field in fields {
                if field.from.trim().is_empty()
                    || from.contains_key(&field.from)
                    || !to.insert(field.to.clone())
                    || !schema.fields.iter().any(|target| target.name == field.to)
                {
                    return Err(format!(
                        "{registered_name} 的字段映射无效或重复：{:?} -> {:?}",
                        field.from, field.to
                    ));
                }
                from.insert(field.from, field.to);
            }
            targets.insert(
                registered_name,
                Target {
                    component: ComponentId(schema.id),
                    fields: from,
                },
            );
        }
        Ok(Self {
            declarations: native_plugins,
            components,
            files,
            targets,
        })
    }

    pub fn declarations(&self) -> &[NativePluginDeclaration] {
        &self.declarations
    }

    pub fn components(&self) -> &ProjectComponents {
        &self.components
    }

    pub fn artifact_paths(&self) -> impl Iterator<Item = &str> {
        self.declarations
            .iter()
            .flat_map(|plugin| [plugin.metadata.as_str(), plugin.library.as_str()])
    }

    /// 只从已验原始字节与仍持有的 DLL 句柄复制。上层负责在新暂存目录中调用和发布。
    pub fn write_artifacts(&self, root: &Path) -> Result<(), String> {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        for (declaration, source) in self.declarations.iter().zip(&self.files) {
            let result = (|| -> io::Result<()> {
                let mut metadata = create_artifact(&root, &declaration.metadata)?;
                metadata.write_all(source.metadata_bytes())?;
                metadata.sync_all()?;
                let mut library = create_artifact(&root, &declaration.library)?;
                let mut pinned = source.library_file();
                pinned.rewind()?;
                io::copy(&mut pinned, &mut library)?;
                library.sync_all()
            })();
            result.map_err(|error| {
                format!("[MIGRATE.PLUGIN_ARTIFACT] {}：{error}", declaration.library)
            })?;
        }
        Ok(())
    }

    pub fn convert(
        &self,
        registered_name: &str,
        fields: Option<&SourcePluginFields>,
    ) -> Result<ComponentData, String> {
        self.map_fields(
            registered_name,
            fields
                .into_iter()
                .flat_map(|fields| &fields.0 .0)
                .map(|(name, value)| {
                    let value = match value {
                        SourceField::F32(value) => Some(f64::from(*value)),
                        SourceField::Other => None,
                    };
                    (name.as_str(), value)
                }),
        )
    }

    pub fn snapshot_name(data: &ComponentData) -> Result<&str, String> {
        snapshot_parts(data).map(|(name, _)| name)
    }

    pub fn convert_snapshot(&self, data: &ComponentData) -> Result<ComponentData, String> {
        let (name, fields) = snapshot_parts(data)?;
        self.convert_snapshot_fields(name, fields)
    }

    pub fn convert_snapshot_fields(
        &self,
        registered_name: &str,
        encoded: &str,
    ) -> Result<ComponentData, String> {
        if encoded.is_empty() {
            return self.map_fields(registered_name, []);
        }
        // 原投影用 ron::Value 抹掉标签。冻结旧 CLI 实测 F32(75.0) 落成 {"speed":[75.0]}。
        // 显式映射承担旧字段身份，只恢复没有超过 f32 精度的单个有限数。
        let UniqueFields(fields) =
            ron::from_str::<UniqueFields<Vec<f64>>>(encoded).map_err(|error| {
                field_error(registered_name, &format!("不能读回旧字段快照：{error}"))
            })?;
        self.map_fields(
            registered_name,
            fields.iter().map(|(name, values)| {
                let value = match values.as_slice() {
                    [value] => recover_f32(*value),
                    _ => None,
                };
                (name.as_str(), value)
            }),
        )
    }

    fn map_fields<'a>(
        &self,
        registered_name: &str,
        fields: impl IntoIterator<Item = (&'a str, Option<f64>)>,
    ) -> Result<ComponentData, String> {
        let target = self.targets.get(registered_name).ok_or_else(|| {
            format!("[MIGRATE.PLUGIN_MAPPING_MISSING] 没有 {registered_name:?} 的组件映射")
        })?;
        let schema = self
            .components
            .registry()
            .get(target.component)
            .expect("映射已通过组件目录校验");
        let mut mapped = BTreeMap::new();
        for (from, value) in fields {
            let name = target
                .fields
                .get(from)
                .ok_or_else(|| field_error(registered_name, &format!("字段 {from:?} 没有映射")))?;
            let value = value.ok_or_else(|| {
                field_error(
                    registered_name,
                    &format!("字段 {from:?} 不能无损恢复为 f32"),
                )
            })?;
            mapped.insert(name.as_str(), Value::F64(value));
        }
        // 预制体覆盖过去替换整张表。把遗漏项也写为新组件默认值，防止日后继承错误。
        let fields = schema
            .fields
            .iter()
            .map(|field| {
                let value = mapped
                    .remove(field.name.as_str())
                    .unwrap_or_else(|| field.default.clone());
                let value = field.decode_f32(&value).map_err(|error| {
                    field_error(registered_name, &format!("字段 {}：{error}", field.name))
                })?;
                Ok((field.name.clone(), Value::F64(f64::from(value))))
            })
            .collect::<Result<_, String>>()?;
        Ok(ComponentData {
            component: target.component,
            fields,
        })
    }
}

fn recover_f32(value: f64) -> Option<f64> {
    let narrow = value as f32;
    if !narrow.is_finite() {
        return None;
    }
    let exact = f64::from(narrow);
    // 支持原 f32 RON 的最短十进制，以及早期中间层输出的精确宽位表示。
    (value.to_bits() == exact.to_bits()
        || narrow
            .to_string()
            .parse::<f64>()
            .is_ok_and(|decimal| decimal.to_bits() == value.to_bits()))
    .then_some(exact)
}

fn field_error(registered_name: &str, error: &str) -> String {
    format!("[MIGRATE.PLUGIN_FIELD] {registered_name:?}：{error}")
}

fn snapshot_parts(data: &ComponentData) -> Result<(&str, &str), String> {
    let mut name = None;
    let mut fields = None;
    if data.component != INACTIVE_PLUGIN_COMPONENT {
        return Err(field_error("", "不是可转换的旧 Rust 组件"));
    }
    for (key, value) in &data.fields {
        match (key.as_str(), value) {
            ("registered_name", Value::String(value)) if name.is_none() => {
                name = Some(value.as_str())
            }
            ("fields", Value::String(value)) if fields.is_none() => fields = Some(value.as_str()),
            _ => {
                return Err(field_error(
                    name.unwrap_or(""),
                    &format!("无效或重复的旧字段 {key:?}"),
                ))
            }
        }
    }
    let name = name
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| field_error("", "缺少旧注册名"))?;
    Ok((name, fields.unwrap_or_default()))
}

fn create_artifact(root: &Path, relative: &str) -> io::Result<File> {
    let mut parent = root.to_path_buf();
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        let next = parent.join(part);
        if parts.peek().is_none() {
            return File::options().write(true).create_new(true).open(next);
        }
        match fs::create_dir(&next) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        parent = next.canonicalize()?;
        if !parent.starts_with(root) || !parent.is_dir() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "插件输出目录越界或不是目录",
            ));
        }
    }
    unreachable!("插件文件路径已经规范化")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_source_preserves_field_type_and_rejects_duplicate_names() {
        let fields: SourcePluginFields =
            ron::from_str(r#"{"speed":F32(75.0),"other":F64(75.0)}"#).unwrap();
        assert!(matches!(fields.0 .0["speed"], SourceField::F32(75.0)));
        assert!(matches!(fields.0 .0["other"], SourceField::Other));
        assert!(
            ron::from_str::<SourcePluginFields>(r#"{"speed":F32(1.0),"speed":F32(2.0)}"#).is_err()
        );
    }

    #[test]
    fn frozen_snapshot_scalar_only_recovers_equal_f32_and_signed_zero() {
        let fields: UniqueFields<Vec<f64>> =
            ron::from_str(r#"{"speed":[75.0],"amplitude":[0.6],"zero":[-0.0]}"#).unwrap();
        assert_eq!(recover_f32(fields.0["speed"][0]), Some(75.0));
        assert_eq!(
            recover_f32(fields.0["amplitude"][0]),
            Some(f64::from(0.6f32))
        );
        assert_eq!(
            recover_f32(fields.0["zero"][0]).unwrap().to_bits(),
            (-0.0f64).to_bits()
        );
        assert!(recover_f32(0.600000001).is_none());
        assert!(recover_f32(f64::NAN).is_none());
    }
}
