//! Post types and taxonomies. Plugins and themes add their own with
//! `register_post_type` and `register_taxonomy`.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct PostType {
    pub name: String,
    pub label: String,
    /// Visitors can open single entries.
    pub public: bool,
    /// `/<name>` lists the entries.
    pub has_archive: bool,
    pub show_in_rest: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Taxonomy {
    pub name: String,
    pub label: String,
    /// Picked with checkboxes like categories, instead of typed like tags.
    pub hierarchical: bool,
    pub post_types: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Registry {
    pub post_types: Vec<PostType>,
    pub taxonomies: Vec<Taxonomy>,
}

const RESERVED: [&str; 14] = [
    "post",
    "page",
    "attachment",
    "revision",
    "nav_menu_item",
    "nav_menu",
    "category",
    "tag",
    "post_tag",
    "author",
    "feed",
    "wordr-admin",
    "wordr-json",
    "wordr-content",
];

/// A new type or taxonomy name: short, URL-safe and not used by WordPress itself.
pub fn is_custom_name(name: &str) -> bool {
    (1..=20).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
        && name.chars().any(|c| c.is_ascii_alphabetic())
        && !RESERVED.contains(&name)
}

impl Default for Registry {
    fn default() -> Self {
        let post_type = |name: &str, label: &str| PostType {
            name: name.to_owned(),
            label: label.to_owned(),
            public: true,
            has_archive: false,
            show_in_rest: true,
        };
        let taxonomy = |name: &str, label: &str, hierarchical| Taxonomy {
            name: name.to_owned(),
            label: label.to_owned(),
            hierarchical,
            post_types: vec!["post".to_owned()],
        };

        Self {
            post_types: vec![post_type("post", "Posts"), post_type("page", "Pages")],
            taxonomies: vec![
                taxonomy("category", "Categories", true),
                taxonomy("post_tag", "Tags", false),
            ],
        }
    }
}

impl Registry {
    pub fn post_type(&self, name: &str) -> Option<&PostType> {
        self.post_types.iter().find(|post_type| post_type.name == name)
    }

    pub fn taxonomy(&self, name: &str) -> Option<&Taxonomy> {
        self.taxonomies.iter().find(|taxonomy| taxonomy.name == name)
    }

    pub fn taxonomies_for(&self, post_type: &str) -> Vec<&Taxonomy> {
        self.taxonomies
            .iter()
            .filter(|taxonomy| taxonomy.post_types.iter().any(|t| t == post_type))
            .collect()
    }

    pub fn custom_types(&self) -> impl Iterator<Item = &PostType> {
        self.post_types
            .iter()
            .filter(|post_type| !matches!(post_type.name.as_str(), "post" | "page"))
    }
}
