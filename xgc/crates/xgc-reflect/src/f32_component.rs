//! 宿主拥有的插件标量声明。这里没有 DLL、回调或磁盘格式的依赖。

use std::collections::HashSet;

use super::{
    ComponentId, ComponentSchema, FieldPath, FieldSchema, FieldType, RegistryError, Value,
};

/// 项目注册首批支持的 f32 数据组件，字段次序由声明者确定。
#[derive(Clone, Debug)]
pub struct F32Component {
    pub id: ComponentId,
    pub name: String,
    pub summary: String,
    pub fields: Vec<F32Field>,
}

/// 一个可编辑标量的默认值及 Inspector 元数据。
#[derive(Clone, Debug)]
pub struct F32Field {
    pub name: String,
    pub default: f32,
    pub range: Option<(f32, f32)>,
    pub step: Option<f32>,
    pub unit: Option<String>,
    pub doc: String,
}

impl From<&xgc_base::plugin_metadata::BehaviorComponent> for F32Component {
    fn from(component: &xgc_base::plugin_metadata::BehaviorComponent) -> Self {
        Self {
            id: ComponentId(component.id),
            name: component.name.clone(),
            summary: component.summary.clone(),
            fields: component
                .fields
                .iter()
                .map(|field| F32Field {
                    name: field.name.clone(),
                    default: field.default,
                    range: field.range.map(|[min, max]| (min, max)),
                    step: field.step,
                    unit: field.unit.clone(),
                    doc: field.doc.clone(),
                })
                .collect(),
        }
    }
}

impl super::Registry {
    /// 登记 DLL 描述只构造签名。函数指针只存在于经授权的宿主中。
    pub fn register_native(
        &mut self,
        component: &xgc_base::plugin_metadata::BehaviorComponent,
    ) -> Result<(), RegistryError> {
        let mut schema = F32Component::from(component).into_schema()?;
        let scalar = |name: &str| {
            let mut field = FieldSchema::from(super::FieldDescriptor::new(
                "return",
                FieldType::F32,
                Value::F64(0.),
            ));
            field.name = name.to_owned();
            field
        };
        for method in &component.methods {
            schema.methods.push(super::MethodSchema {
                name: method.name.clone(),
                summary: String::new(),
                mutable: false,
                parameters: method.parameters.iter().map(|name| scalar(name)).collect(),
                returns: Some(scalar("return")),
                access: vec![super::MethodAccess::Rust],
            });
        }
        self.register_f32_schema(std::sync::Arc::new(schema))
    }
}

impl F32Component {
    pub(super) fn into_schema(self) -> Result<ComponentSchema, RegistryError> {
        if self.id.0 == 0 || !self.name.split('.').all(is_field_name) {
            return Err(RegistryError::InvalidDefinition(format!(
                "组件 {} 的 ID 或名称无效：{:?}",
                self.id, self.name
            )));
        }
        let mut names = HashSet::new();
        for field in &self.fields {
            if !is_field_name(&field.name) || !names.insert(field.name.as_str()) {
                return Err(RegistryError::InvalidDefinition(format!(
                    "{} 的字段名无效或重复：{:?}",
                    self.name, field.name
                )));
            }
        }
        let fields = self
            .fields
            .into_iter()
            .map(|field| field.into_schema(&self.name))
            .collect::<Result<_, _>>()?;
        Ok(ComponentSchema {
            id: self.id.0,
            name: self.name,
            summary: self.summary,
            fields,
            methods: Vec::new(),
        })
    }
}

impl F32Field {
    fn into_schema(self, component: &str) -> Result<FieldSchema, RegistryError> {
        let invalid = |message| {
            RegistryError::InvalidDefinition(format!("{component}.{}：{message}", self.name))
        };
        if self
            .range
            .is_some_and(|(min, max)| !min.is_finite() || !max.is_finite() || min > max)
        {
            return Err(invalid("范围必须为有序的有限数"));
        }
        if self
            .step
            .is_some_and(|step| !step.is_finite() || step <= 0.0)
        {
            return Err(invalid("步进必须为正有限数"));
        }
        let (min, max) = self.range.map_or((None, None), |(min, max)| {
            (Some(f64::from(min)), Some(f64::from(max)))
        });
        let field = FieldSchema {
            name: self.name,
            ty: FieldType::F32.as_str().into(),
            default: Value::F64(f64::from(self.default)),
            required: true,
            unit: self.unit,
            min,
            max,
            step: self.step.map(f64::from),
            read_only: false,
            group: None,
            asset: None,
            doc: self.doc,
            element: None,
            fields: Vec::new(),
            variants: Vec::new(),
        };
        field.decode_f32(&field.default).map_err(|message| {
            RegistryError::InvalidDefinition(format!(
                "{component}.{} 的默认值：{message}",
                field.name
            ))
        })?;
        Ok(field)
    }
}

fn is_field_name(name: &str) -> bool {
    FieldPath::parse(name).is_ok_and(|path| path.is_root())
}

impl FieldSchema {
    /// 项目 f32 字段的数值边界，由声明检查、静态检查及运行列共同使用。
    #[doc(hidden)]
    pub fn decode_f32(&self, value: &Value) -> Result<f32, &'static str> {
        let Value::F64(number) = value else {
            return Err("需要 f32 数值");
        };
        let stored = super::typed::finite_f32(number).ok_or("必须为有限且可表示的 f32 数值")?;
        // 范围使用实际列位宽，十进制输入 0.1 与 f32 声明的边界 0.1 应指向同一个值。
        let canonical = f64::from(stored);
        if self.min.is_some_and(|min| canonical < min)
            || self.max.is_some_and(|max| canonical > max)
        {
            return Err("超出声明范围");
        }
        Ok(stored)
    }
}
