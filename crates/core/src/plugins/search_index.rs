use crate::plugin::{BuiltSiteView, Plugin};
use crate::search::generate_search_index;

pub struct SearchIndexPlugin;

impl Plugin for SearchIndexPlugin {
    fn name(&self) -> &str {
        "search-index"
    }

    fn outputs(&self) -> &'static [crate::plugin::SiteOutput] {
        &[crate::plugin::SiteOutput::Search]
    }

    fn output(&self) -> Option<&dyn crate::plugin::OutputPlugin> {
        Some(self)
    }
}

impl crate::plugin::OutputPlugin for SearchIndexPlugin {
    fn generate_files(
        &self,
        site: &BuiltSiteView<'_>,
    ) -> anyhow::Result<crate::plugin::OutputFiles> {
        let idx = generate_search_index(site.content_pages());
        Ok(vec![(
            "assets/search-index.json".into(),
            serde_json::to_vec(&idx)?,
        )])
    }
}
