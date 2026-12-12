#![cfg(feature = "engine")]

use std::collections::HashMap;

use novel_core::model::navigation::{NavItem, SidebarItem};
use novel_core::plugin::{NavigationHook, NavigationInputs, Plugin};
use novel_core::{DirNovel, Novel};

struct Append(&'static str);

impl Plugin for Append {
    fn name(&self) -> &str {
        self.0
    }

    fn navigation(&self) -> Option<&dyn NavigationHook> {
        Some(self)
    }
}

impl NavigationHook for Append {
    fn transform(
        &self,
        input: &NavigationInputs<'_>,
        nav: &mut Vec<NavItem>,
        sidebar: &mut HashMap<String, Vec<SidebarItem>>,
    ) -> anyhow::Result<()> {
        assert_eq!(input.pages[0].route.route_path, "/guide/start");
        let group = sidebar.get_mut("/guide").unwrap();
        nav[0].text.push_str(self.0);
        group.push(SidebarItem::Link {
            text: nav[0].text.clone(),
            url: nav[0].url.clone(),
        });
        Ok(())
    }
}

#[test]
fn hooks_see_earlier_changes_to_both_trees() {
    let docs = tempfile::tempdir().unwrap();
    std::fs::create_dir(docs.path().join("guide")).unwrap();
    std::fs::write(docs.path().join("guide/start.md"), "# Start").unwrap();

    let site = DirNovel::new(docs.path())
        .plugin(|| Append(" A"))
        .with_standard_plugins()
        .plugin(|| Append(" B"))
        .build()
        .unwrap();
    assert_eq!(site.nav()[0].text, "Guide A B");
    let links = &site.sidebar()["/guide"];
    assert_eq!(links.len(), 3);
    assert!(matches!(&links[1], SidebarItem::Link { text, .. } if text == "Guide A"));
    assert!(matches!(&links[2], SidebarItem::Link { text, .. } if text == "Guide A B"));
}
