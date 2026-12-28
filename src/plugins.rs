//! Plugins are Rhai scripts in `wordr-content/plugins/<slug>/plugin.rhai`. They are
//! loaded on each request, so edits take effect without rebuilding, and they run
//! in a sandbox with no filesystem or network access.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use rhai::module_resolvers::DummyModuleResolver;
use rhai::{AST, Dynamic, Engine, EvalAltResult, FnPtr, Map};
use serde::Serialize;

use crate::wordr::network;
use crate::wordr::types::{self, PostType, Registry, Taxonomy};
use crate::wordr::{content_dir, format, mail, options, time};

#[derive(Debug, Default, Clone, Serialize)]
pub struct PluginInfo {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub update_uri: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Action,
    Filter,
    Shortcode,
    Route,
    Widget,
}

#[derive(Clone)]
struct Hook {
    kind: Kind,
    name: String,
    priority: i64,
    unit: usize,
    callback: FnPtr,
}

#[derive(Default)]
struct State {
    unit: usize,
    hooks: Vec<Hook>,
    options: HashMap<String, String>,
    changed: HashSet<String>,
    registry: Registry,
    widgets: Vec<(String, String)>,
    schedules: Vec<(String, i64)>,
    mail: Vec<(String, String, String)>,
    /// The entry being rendered, for `current_post` and `get_meta`.
    post: Map,
    meta: Map,
    timezone: String,
}

pub struct Extensions {
    engine: Engine,
    units: Vec<(String, AST)>,
    state: Arc<Mutex<State>>,
    hooks: Vec<Hook>,
}

/// Installed plugins, described by the header comments of their `plugin.rhai`.
pub fn installed() -> Vec<PluginInfo> {
    let mut plugins: Vec<PluginInfo> = std::fs::read_dir(content_dir::plugins())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let slug = entry.file_name().into_string().ok()?;
            let source = std::fs::read_to_string(entry.path().join("plugin.rhai")).ok()?;

            Some(describe(slug, &source))
        })
        .collect();

    plugins.sort_by(|a, b| a.slug.cmp(&b.slug));
    plugins
}

fn describe(slug: String, source: &str) -> PluginInfo {
    let header = |key: &str| {
        source
            .lines()
            .take_while(|line| line.starts_with("//") || line.trim().is_empty())
            .find_map(|line| line.trim_start_matches(['/', '!', ' ']).strip_prefix(key))
            .map(|value| value.trim().to_owned())
            .unwrap_or_default()
    };
    let name = header("Plugin Name:");

    PluginInfo {
        name: if name.is_empty() { slug.clone() } else { name },
        description: header("Description:"),
        version: header("Version:"),
        author: header("Author:"),
        update_uri: header("Update URI:"),
        slug,
    }
}

impl Extensions {
    /// Loads the active plugins, then the theme's `functions.rhai`.
    pub async fn load(theme_functions: Option<&Path>) -> laravel::Result<Self> {
        let mut snapshot = HashMap::new();

        for row in crate::wordr::sql(
            "SELECT option_name, option_value FROM wordr_options WHERE autoload IN ('yes', 'on', 'auto')",
        )?
        .select()
        .await?
        {
            snapshot.insert(
                row.try_get::<String>("option_name")?,
                row.try_get::<String>("option_value")?,
            );
        }

        let timezone = time::zone_name().await?;
        let mut extensions = Self::new(snapshot);
        extensions.state.lock().expect("plugin state").timezone = timezone;

        let mut active = network::plugins().await?;

        for slug in options::list("wordr_active_plugins").await? {
            if !active.contains(&slug) {
                active.push(slug);
            }
        }

        for slug in active {
            if content_dir::is_slug(&slug) {
                extensions.add_file(&slug, &content_dir::plugins().join(&slug).join("plugin.rhai"));
            }
        }

        if let Some(path) = theme_functions {
            extensions.add_file("theme", path);
        }

        extensions.run_action("init", None);

        Ok(extensions)
    }

    pub fn new(options: HashMap<String, String>) -> Self {
        let state = Arc::new(Mutex::new(State {
            options,
            ..State::default()
        }));

        Self {
            engine: engine(&state),
            units: Vec::new(),
            state,
            hooks: Vec::new(),
        }
    }

    /// Runs a script's top level so it can register hooks. A broken plugin is
    /// logged and skipped so it cannot take the site down.
    pub fn add_file(&mut self, name: &str, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(source) => self.add_source(name, &source),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!("plugin {name}: {error}"),
        }
    }

    pub fn add_source(&mut self, name: &str, source: &str) {
        let ast = match self.engine.compile(source) {
            Ok(ast) => ast,
            Err(error) => return tracing::warn!("plugin {name}: {error}"),
        };

        let first_new = {
            let mut state = self.state.lock().expect("plugin state");
            state.unit = self.units.len();
            state.hooks.len()
        };
        let result = self.engine.run_ast(&ast);
        let mut state = self.state.lock().expect("plugin state");

        if let Err(error) = result {
            tracing::warn!("plugin {name}: {error}");
            state.hooks.truncate(first_new);
            return;
        }

        self.units.push((name.to_owned(), ast));
        self.hooks = state.hooks.clone();
        // Stable sort: equal priorities keep registration order.
        self.hooks.sort_by_key(|hook| hook.priority);
    }

    /// Calls a hook with `argument`, or with nothing if it takes no parameters.
    fn call(&self, hook: &Hook, argument: Option<Dynamic>) -> Option<Dynamic> {
        let (name, ast) = &self.units[hook.unit];
        let call = |args: Vec<Dynamic>| hook.callback.call::<Dynamic>(&self.engine, ast, args);
        let result = match argument {
            Some(argument) => match call(vec![argument]) {
                Err(error) if matches!(*error, EvalAltResult::ErrorFunctionNotFound(..)) => call(Vec::new()),
                result => result,
            },
            None => call(Vec::new()),
        };

        result
            .inspect_err(|error| tracing::warn!("plugin {name}, hook {}: {error}", hook.name))
            .ok()
    }

    fn matching<'a: 'n, 'n>(&'a self, kind: Kind, name: &'n str) -> impl Iterator<Item = &'a Hook> + 'n {
        self.hooks
            .iter()
            .filter(move |hook| hook.kind == kind && hook.name == name)
    }

    /// Runs an action and concatenates the strings its callbacks return.
    pub fn run_action(&self, name: &str, argument: Option<Dynamic>) -> String {
        self.matching(Kind::Action, name)
            .filter_map(|hook| self.call(hook, argument.clone()))
            .filter_map(|output| output.into_string().ok())
            .collect()
    }

    /// Passes `value` through each filter. A callback that fails or returns a
    /// non-string leaves the value unchanged.
    pub fn apply_filters(&self, name: &str, value: String) -> String {
        self.matching(Kind::Filter, name).fold(value, |value, hook| {
            self.call(hook, Some(value.clone().into()))
                .and_then(|output| output.into_string().ok())
                .unwrap_or(value)
        })
    }

    /// Expands `[tag a="b"]content[/tag]` for every registered shortcode.
    pub fn do_shortcodes(&self, content: &str) -> String {
        self.shortcodes(content, 0)
    }

    fn shortcodes(&self, content: &str, depth: u8) -> String {
        let mut output = String::new();
        let mut rest = content;

        while let Some(start) = rest.find('[') {
            output.push_str(&rest[..start]);
            rest = &rest[start..];

            let Some((hook, attributes, inner, length)) = self.parse_shortcode(rest) else {
                output.push('[');
                rest = &rest[1..];
                continue;
            };
            let inner = if depth < 5 {
                self.shortcodes(inner, depth + 1)
            } else {
                inner.to_owned()
            };
            let (name, ast) = &self.units[hook.unit];
            let full = hook
                .callback
                .call::<Dynamic>(&self.engine, ast, (attributes.clone(), inner));
            let result = match full {
                Err(error) if matches!(*error, EvalAltResult::ErrorFunctionNotFound(..)) => {
                    hook.callback.call::<Dynamic>(&self.engine, ast, (attributes,))
                }
                result => result,
            };

            match result {
                Ok(value) => output.push_str(&value.into_string().unwrap_or_default()),
                Err(error) => tracing::warn!("plugin {name}, shortcode {}: {error}", hook.name),
            }

            rest = &rest[length..];
        }

        output.push_str(rest);
        output
    }

    fn parse_shortcode<'s, 'a>(&'s self, text: &'a str) -> Option<(&'s Hook, Map, &'a str, usize)> {
        let close = closing_bracket(text)?;
        let body = &text[1..close];
        let self_closing = body.ends_with('/');
        let body = body.trim_end_matches('/');
        let tag_end = body.find(char::is_whitespace).unwrap_or(body.len());
        let tag = &body[..tag_end];
        let hook = self.matching(Kind::Shortcode, tag).last()?;
        let attributes = parse_attributes(&body[tag_end..]);
        let after = &text[close + 1..];
        let end_tag = format!("[/{tag}]");

        match after.find(&end_tag).filter(|_| !self_closing) {
            Some(end) => Some((hook, attributes, &after[..end], close + 1 + end + end_tag.len())),
            None => Some((hook, attributes, "", close + 1)),
        }
    }

    /// Runs a REST route registered with `register_rest_route`.
    pub fn rest_route(&self, method: &str, path: &str, request: Map) -> Option<serde_json::Value> {
        let key = format!("{method} {}", path.trim_matches('/'));
        let hook = self.matching(Kind::Route, &key).last()?;
        let output = self.call(hook, Some(request.into()))?;

        rhai::serde::from_dynamic(&output).ok()
    }

    pub fn registry(&self) -> Registry {
        self.state.lock().expect("plugin state").registry.clone()
    }

    /// Widget types added by plugins, as (id, label).
    pub fn widget_types(&self) -> Vec<(String, String)> {
        self.state.lock().expect("plugin state").widgets.clone()
    }

    pub fn widget(&self, id: &str, content: &str) -> Option<String> {
        let hook = self.matching(Kind::Widget, id).last()?;

        self.call(hook, Some(content.to_owned().into()))?.into_string().ok()
    }

    /// Events registered with `schedule_event`, as (action, seconds).
    pub fn schedules(&self) -> Vec<(String, i64)> {
        self.state.lock().expect("plugin state").schedules.clone()
    }

    pub fn set_post(&self, post: Map, meta: Map) {
        let mut state = self.state.lock().expect("plugin state");
        state.post = post;
        state.meta = meta;
    }

    /// Saves changed options and sends the mail that scripts queued.
    pub async fn finish(&self) -> laravel::Result<()> {
        self.save_options().await?;

        let queued = std::mem::take(&mut self.state.lock().expect("plugin state").mail);

        for (to, subject, body) in queued {
            mail::send(&to, &subject, &body).await;
        }

        Ok(())
    }

    /// Persists the options that scripts changed with `update_option`.
    async fn save_options(&self) -> laravel::Result<()> {
        let changes: Vec<(String, String)> = {
            let mut state = self.state.lock().expect("plugin state");
            let names: Vec<String> = state.changed.drain().collect();
            names
                .into_iter()
                .filter_map(|name| state.options.get(&name).map(|v| (name.clone(), v.clone())))
                .collect()
        };

        for (name, value) in changes {
            options::set(&name, &value).await?;
        }

        Ok(())
    }
}

fn engine(state: &Arc<Mutex<State>>) -> Engine {
    let mut engine = Engine::new();

    engine.set_module_resolver(DummyModuleResolver::new());
    engine.disable_symbol("eval");
    engine.set_max_operations(500_000);
    engine.set_max_call_levels(32);
    engine.set_max_expr_depths(64, 32);
    engine.set_max_string_size(1 << 20);
    engine.set_max_array_size(10_000);
    engine.set_max_map_size(10_000);
    engine.on_print(|text| tracing::info!("plugin: {text}"));

    for (function, kind) in [
        ("add_action", Kind::Action),
        ("add_filter", Kind::Filter),
        ("add_shortcode", Kind::Shortcode),
    ] {
        let register = {
            let state = state.clone();
            move |name: &str, callback: FnPtr, priority: i64| {
                let mut state = state.lock().expect("plugin state");
                let unit = state.unit;
                state.hooks.push(Hook {
                    kind,
                    name: name.to_owned(),
                    priority,
                    unit,
                    callback,
                });
            }
        };
        let with_default = register.clone();

        engine.register_fn(function, move |name: &str, callback: FnPtr| {
            with_default(name, callback, 10)
        });
        engine.register_fn(function, register);
    }

    let routes = state.clone();
    engine.register_fn(
        "register_rest_route",
        move |method: &str, path: &str, callback: FnPtr| {
            let mut state = routes.lock().expect("plugin state");
            let unit = state.unit;
            let name = format!("{} {}", method.to_uppercase(), path.trim_matches('/'));
            state.hooks.push(Hook {
                kind: Kind::Route,
                name,
                priority: 10,
                unit,
                callback,
            });
        },
    );

    let read = state.clone();
    engine.register_fn("get_option", move |name: &str| -> String {
        read.lock()
            .expect("plugin state")
            .options
            .get(name)
            .cloned()
            .unwrap_or_default()
    });
    let write = state.clone();
    engine.register_fn("update_option", move |name: &str, value: &str| {
        // Plugins may only write their own settings, never roles or site configuration...
        if !name.starts_with("plugin_") {
            tracing::warn!("update_option(\"{name}\") ignored: plugin option names start with `plugin_`");
            return;
        }

        let mut state = write.lock().expect("plugin state");
        state.options.insert(name.to_owned(), value.to_owned());
        state.changed.insert(name.to_owned());
    });

    engine.register_fn("esc_html", |text: &str| format::escape(text));
    engine.register_fn("esc_attr", |text: &str| format::escape(text));
    engine.register_fn("strip_tags", |text: &str| format::strip_tags(text));
    engine.register_fn("sanitize_title", |text: &str| format::slugify(text));
    let clock = state.clone();
    engine.register_fn("current_time", move || {
        time::local_in(&clock.lock().expect("plugin state").timezone)
    });

    let post = state.clone();
    engine.register_fn("current_post", move || post.lock().expect("plugin state").post.clone());
    let meta = state.clone();
    engine.register_fn("get_meta", move |key: &str| -> String {
        let state = meta.lock().expect("plugin state");
        state
            .meta
            .get(key)
            .and_then(|value| value.clone().into_string().ok())
            .unwrap_or_default()
    });

    let outbox = state.clone();
    engine.register_fn("wordr_mail", move |to: &str, subject: &str, body: &str| {
        let mut state = outbox.lock().expect("plugin state");

        if state.mail.len() < 10 && to.contains('@') {
            state.mail.push((to.to_owned(), subject.to_owned(), body.to_owned()));
        }
    });

    let events = state.clone();
    engine.register_fn("schedule_event", move |name: &str, seconds: i64| {
        let mut state = events.lock().expect("plugin state");

        if !state.schedules.iter().any(|(known, _)| known == name) {
            state.schedules.push((name.to_owned(), seconds.max(60)));
        }
    });

    let widgets = state.clone();
    engine.register_fn("register_widget", move |id: &str, label: &str, callback: FnPtr| {
        let mut state = widgets.lock().expect("plugin state");
        let unit = state.unit;
        state.widgets.push((id.to_owned(), label.to_owned()));
        state.hooks.push(Hook {
            kind: Kind::Widget,
            name: id.to_owned(),
            priority: 10,
            unit,
            callback,
        });
    });

    let registered = state.clone();
    engine.register_fn("register_post_type", move |name: &str, options: Map| {
        if !types::is_custom_name(name) {
            tracing::warn!("register_post_type(\"{name}\") ignored: the name is reserved or invalid");
            return;
        }

        let mut state = registered.lock().expect("plugin state");

        if state.registry.post_type(name).is_none() && state.registry.taxonomy(name).is_none() {
            let public = flag(&options, "public", true);
            state.registry.post_types.push(PostType {
                name: name.to_owned(),
                label: text(&options, "label", name),
                public,
                has_archive: public && flag(&options, "has_archive", false),
                show_in_rest: public && flag(&options, "show_in_rest", false),
            });
        }
    });

    let registered = state.clone();
    engine.register_fn("register_taxonomy", move |name: &str, object: Dynamic, options: Map| {
        if !types::is_custom_name(name) {
            tracing::warn!("register_taxonomy(\"{name}\") ignored: the name is reserved or invalid");
            return;
        }

        let post_types = match object.clone().into_string() {
            Ok(one) => vec![one],
            Err(_) => object
                .into_array()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.into_string().ok())
                .collect(),
        };
        let mut state = registered.lock().expect("plugin state");

        if state.registry.taxonomy(name).is_none() && state.registry.post_type(name).is_none() {
            state.registry.taxonomies.push(Taxonomy {
                name: name.to_owned(),
                label: text(&options, "label", name),
                hierarchical: flag(&options, "hierarchical", false),
                post_types,
            });
        }
    });

    engine
}

fn flag(options: &Map, key: &str, default: bool) -> bool {
    options
        .get(key)
        .and_then(|value| value.as_bool().ok())
        .unwrap_or(default)
}

fn text(options: &Map, key: &str, default: &str) -> String {
    options
        .get(key)
        .and_then(|value| value.clone().into_string().ok())
        .unwrap_or_else(|| default.to_owned())
}

/// The index of the `]` that ends the opening tag, skipping quoted values.
fn closing_bracket(text: &str) -> Option<usize> {
    let mut quote = None;

    for (i, c) in text.char_indices().skip(1) {
        match (quote, c) {
            (None, ']') => return Some(i),
            (None, '[' | '\n') => return None,
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }

    None
}

fn parse_attributes(text: &str) -> Map {
    let mut attributes = Map::new();
    let mut rest = text.trim_start();

    while let Some((key, after)) = rest.split_once('=') {
        let (value, remaining) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
            _ => after.split_once(char::is_whitespace).unwrap_or((after, "")),
        };

        attributes.insert(key.trim().into(), value.to_owned().into());
        rest = remaining.trim_start();
    }

    attributes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(source: &str) -> Extensions {
        let mut extensions = Extensions::new(HashMap::new());
        extensions.add_source("test", source);
        extensions
    }

    #[test]
    fn hooks_run_in_priority_order() {
        let extensions = load(
            r#"
            add_filter("the_title", |t| t + " b", 20);
            fn first(t) { t + " a" }
            add_filter("the_title", Fn("first"), 5);
            add_action("wordr_head", || "<meta>");
            "#,
        );

        assert_eq!(extensions.apply_filters("the_title", "x".into()), "x a b");
        assert_eq!(extensions.run_action("wordr_head", None), "<meta>");
        assert_eq!(extensions.run_action("wordr_head", Some("ignored".into())), "<meta>");
    }

    #[test]
    fn shortcodes_receive_attributes_and_content() {
        let extensions = load(r#"add_shortcode("box", |a, inner| `<div class="${a.color}">${inner}</div>`);"#);

        assert_eq!(
            extensions.do_shortcodes(r#"a [box color="red"]hi[/box] [unknown] [box color=blue /] b"#),
            r#"a <div class="red">hi</div> [unknown] <div class="blue"></div> b"#
        );
    }

    #[test]
    fn broken_and_runaway_plugins_are_contained() {
        let mut extensions = load(r#"add_filter("the_title", |t| { loop {} });"#);
        extensions.add_source("syntax", "fn (");
        extensions.add_source("import", r#"import "secrets" as s; add_action("wordr_head", || "x");"#);

        assert_eq!(extensions.apply_filters("the_title", "safe".into()), "safe");
        assert_eq!(extensions.run_action("wordr_head", None), "");
    }
}
