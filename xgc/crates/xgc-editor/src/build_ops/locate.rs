//! 体检报告只是定位线索。执行时重新读取索引并按原挂载与字段唯一匹配。
use crate::{
    resource_ops::{Binding, Library, Usage},
    EditorState,
};
use xgc_host::build_progress::Reference;

const CHANGED: &str = "Reference changed. Run Check Project again.";

pub(crate) fn binding(site: &Reference) -> Option<Binding> {
    let slot = match site.kind.as_str() {
        "Model" => Binding::Model,
        "Material" => Binding::Material,
        "Audio" => Binding::Audio,
        "Script" => {
            let index = site
                .field
                .strip_prefix("paths[")?
                .strip_suffix(']')?
                .parse()
                .ok()?;
            Binding::Script(Some(index))
        }
        _ => return None,
    };
    (slot.field_path() == site.field).then_some(slot)
}

impl EditorState {
    pub(crate) fn checked_usage(&self, site: &Reference) -> Result<Usage, &'static str> {
        let project = self.project.as_ref().ok_or("Open a project first.")?;
        self.check_scene_binding(None)?;
        let slot = binding(site).ok_or(CHANGED)?;
        let scan = self.browser_assets();
        if scan.failed.is_some() {
            return Err("Incomplete asset index. Check folder access and retry.");
        }
        let library = Library::collect(
            project.root(),
            &scan.files,
            &project.manifest().search_paths,
        );
        let path = library.resolve(slot, &site.value);
        if site.resolved.as_deref() != path {
            return Err(CHANGED);
        }
        let document = site.document.replace('\\', "/");
        // 重新生成带完整挂载列表的 Usage，切场确认期间换槽也必须拒绝。
        let refs = self.resource_references(slot, &library, &scan.files);
        let mut matches = refs.rows(path).iter().filter(|row| {
            row.source == document
                && row.entity.raw() == site.entity
                && row.slot == slot
                && row.reference == site.value
        });
        let row = matches.next().ok_or(CHANGED)?;
        if matches.next().is_some() {
            return Err("Ambiguous reference. Inspect it in Resource Picker.");
        }
        Ok(row.clone())
    }
}
