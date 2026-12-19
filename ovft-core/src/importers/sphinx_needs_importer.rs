use crate::config::Config;
use crate::core::{ItemStatus, Location, SpecificationItem, SpecificationItemId};
use crate::Result;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

type Options = BTreeMap<String, String>;

/// Imports Sphinx-Needs directives and needs.json documents without running Sphinx.
/// [impl->dsn~sphinx-needs-importer~1]
#[derive(Clone)]
pub struct SphinxNeedsImporter {
    need_types: HashSet<String>,
    link_types: HashSet<String>,
    reverse_link_types: HashSet<String>,
    exclude_patterns: Vec<String>,
}

#[derive(Clone)]
struct NeedDraft {
    item: SpecificationItem,
    original_id: String,
    need_type: String,
    title: String,
    content: String,
    options: Options,
    path: PathBuf,
    line: u32,
}

#[derive(Clone)]
struct NeedExtension {
    selector: String,
    options: Options,
    path: PathBuf,
    line: u32,
    priority: u32,
}

#[derive(Clone)]
struct NeedImport {
    source: String,
    options: Options,
    path: PathBuf,
    line: u32,
}

#[derive(Default)]
struct ParsedMarkup {
    needs: Vec<NeedDraft>,
    extensions: Vec<NeedExtension>,
    imports: Vec<NeedImport>,
}

impl SphinxNeedsImporter {
    pub fn new() -> Self {
        Self::with_config(&Config::default())
    }

    pub fn with_config(config: &Config) -> Self {
        Self {
            need_types: config
                .sphinx_types
                .iter()
                .map(|kind| kind.to_ascii_lowercase())
                .collect(),
            link_types: config
                .sphinx_link_types
                .iter()
                .map(|kind| kind.to_ascii_lowercase())
                .collect(),
            reverse_link_types: config
                .sphinx_reverse_link_types
                .iter()
                .map(|kind| kind.to_ascii_lowercase())
                .collect(),
            exclude_patterns: config.exclude_patterns.clone(),
        }
    }

    pub fn import_from_directory(&self, dir: &Path) -> Result<Vec<SpecificationItem>> {
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut documents = Vec::new();
        for entry in WalkDir::new(dir).into_iter().filter_map(|entry| entry.ok()) {
            let path = entry.path();
            if !path.is_file() || self.is_excluded_path(path, dir) || !is_sphinx_file(path) {
                continue;
            }
            documents.push((path.to_path_buf(), fs::read_to_string(path)?));
        }
        self.parse_documents(&documents)
    }

    fn is_excluded_path(&self, path: &Path, root: &Path) -> bool {
        if is_excluded(path) {
            return true;
        }
        let relative = path.strip_prefix(root).unwrap_or(path);
        let relative = relative.to_string_lossy();
        let full = path.to_string_lossy();
        self.exclude_patterns.iter().any(|pattern| {
            glob::Pattern::new(pattern).is_ok_and(|pattern| {
                pattern.matches(&relative)
                    || pattern.matches(&full)
                    || (path.file_name().is_some_and(|name| {
                        !pattern.as_str().contains('/')
                            && pattern.matches(name.to_string_lossy().as_ref())
                    }))
            })
        })
    }

    pub fn import_from_file(&self, path: &Path) -> Result<Vec<SpecificationItem>> {
        let content = fs::read_to_string(path)?;
        self.parse_documents(&[(path.to_path_buf(), content)])
    }

    pub fn parse_rst(&self, content: &str, path: &Path) -> Result<Vec<SpecificationItem>> {
        self.parse_documents(&[(path.to_path_buf(), content.to_string())])
    }

    pub fn parse_myst(&self, content: &str, path: &Path) -> Result<Vec<SpecificationItem>> {
        self.parse_documents(&[(path.to_path_buf(), content.to_string())])
    }

    pub fn parse_needs_json(&self, content: &str, path: &Path) -> Result<Vec<SpecificationItem>> {
        self.parse_documents(&[(path.to_path_buf(), content.to_string())])
    }

    /// Parse a virtual document set. Local needimport paths are resolved against
    /// this set first, which makes the same workflow available in WASM and on disk.
    pub fn parse_documents(
        &self,
        documents: &[(PathBuf, String)],
    ) -> Result<Vec<SpecificationItem>> {
        let document_map: HashMap<PathBuf, &String> = documents
            .iter()
            .map(|(path, content)| (normalize_path(path), content))
            .collect();
        let source_root = common_document_root(documents);
        let mut parsed = ParsedMarkup::default();

        for (path, content) in documents {
            let mut file_parsed = match extension(path).as_deref() {
                Some("rst") => self.parse_rst_markup(path, content),
                Some("md" | "markdown") => self.parse_myst_markup(path, content),
                _ => ParsedMarkup::default(),
            };
            parsed.needs.append(&mut file_parsed.needs);
            parsed.extensions.append(&mut file_parsed.extensions);
            parsed.imports.append(&mut file_parsed.imports);
        }

        let mut imported_paths = HashSet::new();
        for import in &parsed.imports {
            let Some((path, content)) = resolve_import(import, &document_map, &source_root) else {
                log::warn!(
                    "Sphinx-Needs import not found: {} at {}:{}",
                    import.source,
                    import.path.display(),
                    import.line
                );
                continue;
            };
            imported_paths.insert(normalize_path(&path));
            match self.parse_json_import(&content, &path, Some(import)) {
                Ok(mut needs) => parsed.needs.append(&mut needs),
                Err(error) => log::warn!(
                    "Failed to import Sphinx-Needs JSON {}: {}",
                    path.display(),
                    error
                ),
            }
        }

        for (path, content) in documents {
            if extension(path).as_deref() != Some("json")
                || imported_paths.contains(&normalize_path(path))
            {
                continue;
            }
            match self.parse_json_import(content, path, None) {
                Ok(mut needs) => parsed.needs.append(&mut needs),
                Err(error) => log::warn!(
                    "Failed to parse Sphinx-Needs JSON {}: {}",
                    path.display(),
                    error
                ),
            }
        }

        self.apply_extensions(&mut parsed.needs, &parsed.extensions);
        self.apply_reverse_links(&mut parsed.needs);
        parsed.needs.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then(a.line.cmp(&b.line))
                .then(a.original_id.cmp(&b.original_id))
        });
        Ok(parsed.needs.into_iter().map(|need| need.item).collect())
    }

    fn parse_rst_markup(&self, path: &Path, content: &str) -> ParsedMarkup {
        let lines: Vec<&str> = content.lines().collect();
        let directive_re =
            Regex::new(r"^(\s*)\.\.\s+(?:need:)?([A-Za-z][A-Za-z0-9_-]*)::\s*(.*)$").unwrap();
        let qualified_re = Regex::new(r"^\s*\.\.\s+need:[A-Za-z][A-Za-z0-9_-]*::").unwrap();
        let mut parsed = ParsedMarkup::default();
        let mut index = 0;

        while index < lines.len() {
            let Some(captures) = directive_re.captures(lines[index]) else {
                index += 1;
                continue;
            };
            let indent = captures.get(1).unwrap().as_str().len();
            let name = captures.get(2).unwrap().as_str().to_ascii_lowercase();
            let argument = captures.get(3).unwrap().as_str().trim().to_string();
            let end = rst_block_end(&lines, index + 1, indent);

            if matches!(
                name.as_str(),
                "code" | "code-block" | "raw" | "literalinclude"
            ) {
                index = end;
                continue;
            }

            let (options, body) = parse_rst_body(&lines[index + 1..end], indent);
            let qualified = qualified_re.is_match(lines[index]);
            self.process_directive(
                &mut parsed,
                path,
                index as u32 + 1,
                &name,
                qualified,
                &argument,
                options,
                &body,
            );
            index += 1;
        }
        parsed
    }

    fn parse_myst_markup(&self, path: &Path, content: &str) -> ParsedMarkup {
        let lines: Vec<&str> = content.lines().collect();
        let directive_re = Regex::new(r"^(\s*)(`{3,}|~{3,})\{(need:)?([^}]+)\}\s*(.*)$").unwrap();
        let plain_fence_re = Regex::new(r"^\s*(`{3,}|~{3,})").unwrap();
        let mut parsed = ParsedMarkup::default();
        let mut index = 0;

        while index < lines.len() {
            if let Some(captures) = directive_re.captures(lines[index]) {
                let fence = captures.get(2).unwrap().as_str();
                let qualified = captures.get(3).is_some();
                let name = captures
                    .get(4)
                    .unwrap()
                    .as_str()
                    .trim()
                    .to_ascii_lowercase();
                let argument = captures.get(5).unwrap().as_str().trim().to_string();
                let end = myst_block_end(&lines, index + 1, fence);
                let (options, body) = parse_myst_body(&lines[index + 1..end]);
                self.process_directive(
                    &mut parsed,
                    path,
                    index as u32 + 1,
                    &name,
                    qualified,
                    &argument,
                    options,
                    &body,
                );
                index = end + 1;
                continue;
            }

            if let Some(captures) = plain_fence_re.captures(lines[index]) {
                let fence = captures.get(1).unwrap().as_str();
                index = myst_block_end(&lines, index + 1, fence) + 1;
            } else {
                index += 1;
            }
        }
        parsed
    }

    #[allow(clippy::too_many_arguments)]
    fn process_directive(
        &self,
        parsed: &mut ParsedMarkup,
        path: &Path,
        line: u32,
        name: &str,
        qualified: bool,
        argument: &str,
        options: Options,
        body: &[String],
    ) {
        if name == "needextend" {
            parsed.extensions.push(NeedExtension {
                selector: argument.to_string(),
                priority: options
                    .get("extend_priority")
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(500),
                options,
                path: path.to_path_buf(),
                line,
            });
            return;
        }
        if name == "needimport" {
            parsed.imports.push(NeedImport {
                source: argument.to_string(),
                options,
                path: path.to_path_buf(),
                line,
            });
            return;
        }

        let is_need = qualified || self.need_types.contains(name) || options.contains_key("id");
        if !is_need {
            return;
        }

        let need_type = if name == "need" {
            options
                .get("type")
                .cloned()
                .unwrap_or_else(|| "req".to_string())
        } else {
            name.to_string()
        };
        let content = body.join("\n").trim().to_string();
        if let Some(need) = self.build_need(
            &need_type,
            argument,
            options,
            content,
            path.to_path_buf(),
            line,
        ) {
            self.add_content_parts(parsed, &need);
            parsed.needs.push(need);
        }
    }

    fn build_need(
        &self,
        need_type: &str,
        title: &str,
        options: Options,
        content: String,
        path: PathBuf,
        line: u32,
    ) -> Option<NeedDraft> {
        if options.get("delete").is_some_and(|value| is_true(value)) {
            return None;
        }

        let title = if title.trim().is_empty() && options.contains_key("title_from_content") {
            first_sentence(&content)
        } else {
            title.trim().to_string()
        };
        let original_id = options
            .get("id")
            .cloned()
            .unwrap_or_else(|| format!("OVFT_{:016X}", stable_hash(title.as_bytes())));
        let artifact_type = canonical_type(need_type);
        let id = SpecificationItemId::parse(&original_id).unwrap_or_else(|_| {
            SpecificationItemId::new(artifact_type.clone(), normalize_name(&original_id), 1)
        });
        let location = Location::new(path.clone(), line);
        let mut builder = SpecificationItem::builder(id)
            .alias(original_id.clone())
            .attribute("sphinx_need".to_string(), "true".to_string())
            .location(location)
            .needs_multiple(split_list(options.get("needs").map_or("", String::as_str)))
            .tags(split_list(options.get("tags").map_or("", String::as_str)));

        if !title.is_empty() {
            builder = builder.title(title.clone());
        }
        if !content.is_empty() {
            builder = builder.description(content.clone());
        }
        if let Some(status) = options.get("status") {
            builder = builder
                .status(map_status(status))
                .attribute("sphinx_status".to_string(), status.clone());
        }

        for (name, value) in &options {
            if is_metadata_option(name, &self.link_types) {
                continue;
            }
            let value = if name == "version" {
                value
                    .parse::<u32>()
                    .map(|version| version.to_string())
                    .unwrap_or_else(|_| value.clone())
            } else {
                value.clone()
            };
            builder = builder.attribute(name.clone(), value);
        }
        for target in self.option_links(&options) {
            builder = builder.covers(SpecificationItemId::new(String::new(), target, 0));
        }

        Some(NeedDraft {
            item: builder.build(),
            original_id,
            need_type: artifact_type,
            title,
            content,
            options,
            path,
            line,
        })
    }

    fn add_content_parts(&self, parsed: &mut ParsedMarkup, parent: &NeedDraft) {
        let part_re =
            Regex::new(r"(?::(?:np|need_part):|\{(?:np|need_part)\})`\(([^)]+)\)\s*([^`]+)`")
                .unwrap();
        for captures in part_re.captures_iter(&parent.content) {
            let part_name = captures.get(1).unwrap().as_str().trim();
            let text = captures.get(2).unwrap().as_str().trim();
            let mut options = Options::new();
            options.insert(
                "id".to_string(),
                format!("{}.{}", parent.original_id, part_name),
            );
            options.insert("links".to_string(), parent.original_id.clone());
            if let Some(part) = self.build_need(
                "part",
                part_name,
                options,
                text.to_string(),
                parent.path.clone(),
                parent.line,
            ) {
                parsed.needs.push(part);
            }
        }
    }

    fn option_links(&self, options: &Options) -> Vec<String> {
        let mut links = Vec::new();
        for (name, value) in options {
            let normalized = name.to_ascii_lowercase();
            if !self.link_types.contains(&normalized)
                && !normalized.ends_with("_needs")
                && !normalized.ends_with("_links")
            {
                continue;
            }
            links.extend(
                split_list(value)
                    .into_iter()
                    .map(|target| clean_link_target(&target))
                    .filter(|target| !target.is_empty()),
            );
        }
        links.sort();
        links.dedup();
        links
    }

    fn option_links_for_types(&self, options: &Options, types: &HashSet<String>) -> Vec<String> {
        let mut links = Vec::new();
        for (name, value) in options {
            if !types.contains(&name.to_ascii_lowercase()) {
                continue;
            }
            links.extend(
                split_list(value)
                    .into_iter()
                    .map(|target| clean_link_target(&target))
                    .filter(|target| !target.is_empty()),
            );
        }
        links.sort();
        links.dedup();
        links
    }

    fn parse_json_import(
        &self,
        content: &str,
        path: &Path,
        import: Option<&NeedImport>,
    ) -> Result<Vec<NeedDraft>> {
        let root: Value = serde_json::from_str(content)?;
        let requested_version = import.and_then(|value| value.options.get("version"));
        let version_name = requested_version.cloned().or_else(|| {
            root.get("current_version")
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        let version = version_name
            .as_ref()
            .and_then(|name| root.get("versions")?.get(name))
            .unwrap_or(&root);
        let Some(records) = version.get("needs").and_then(Value::as_object) else {
            return Ok(Vec::new());
        };

        let prefix = import
            .map(|value| {
                if let Some(namespace) = value.options.get("namespace") {
                    format!("{}::", namespace)
                } else {
                    value.options.get("id_prefix").cloned().unwrap_or_default()
                }
            })
            .unwrap_or_default();
        let selected_ids: Option<HashSet<String>> = import
            .and_then(|value| value.options.get("ids"))
            .map(|ids| split_list(ids).into_iter().collect());
        let raw_ids: HashSet<&str> = records.keys().map(String::as_str).collect();
        let mut needs = Vec::new();

        for (record_id, record) in records {
            if selected_ids
                .as_ref()
                .is_some_and(|ids| !ids.contains(record_id))
            {
                continue;
            }
            let Some(object) = record.as_object() else {
                continue;
            };
            let mut options = Options::new();
            for (name, value) in object {
                if name.ends_with("_back")
                    || matches!(
                        name.as_str(),
                        "parts" | "content" | "description" | "title" | "type"
                    )
                {
                    continue;
                }
                if name == "id" {
                    continue;
                }
                if let Some(value) = json_option_value(value) {
                    options.insert(name.clone(), value);
                }
            }
            options.insert("id".to_string(), format!("{}{}", prefix, record_id));
            options.insert("is_imported".to_string(), "true".to_string());
            if let Some(import) = import {
                if let Some(tags) = import.options.get("tags") {
                    let combined = [options.get("tags").cloned(), Some(tags.clone())]
                        .into_iter()
                        .flatten()
                        .filter(|value| !value.is_empty())
                        .collect::<Vec<_>>()
                        .join(",");
                    options.insert("tags".to_string(), combined);
                }
                for name in ["hide", "collapse", "layout", "style", "template"] {
                    if let Some(value) = import.options.get(name) {
                        options.insert(name.to_string(), value.clone());
                    }
                }
            }
            for value in options.values_mut() {
                if value == &format!("{}{}", prefix, record_id) {
                    continue;
                }
                *value = prefix_record_links(value, &raw_ids, &prefix);
            }

            let title = object
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(record_id);
            let need_type = object.get("type").and_then(Value::as_str).unwrap_or("req");
            let body = object
                .get("content")
                .or_else(|| object.get("description"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let (location_path, line) = import
                .map(|value| (value.path.clone(), value.line))
                .unwrap_or_else(|| (path.to_path_buf(), 1));
            if let Some(need) =
                self.build_need(need_type, title, options, body, location_path, line)
            {
                if let Some(filter) = import.and_then(|value| value.options.get("filter")) {
                    if !matches_filter(&need, filter, &need.path) {
                        continue;
                    }
                }
                self.add_stated_parts(&mut needs, &need, object.get("parts"));
                needs.push(need);
            }
        }
        Ok(needs)
    }

    fn add_stated_parts(
        &self,
        needs: &mut Vec<NeedDraft>,
        parent: &NeedDraft,
        parts: Option<&Value>,
    ) {
        let Some(parts) = parts.and_then(Value::as_object) else {
            return;
        };
        for (part_name, value) in parts {
            let text = value
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or(part_name);
            let mut options = Options::new();
            options.insert(
                "id".to_string(),
                format!("{}.{}", parent.original_id, part_name),
            );
            options.insert("links".to_string(), parent.original_id.clone());
            if let Some(part) = self.build_need(
                "part",
                part_name,
                options,
                text.to_string(),
                parent.path.clone(),
                parent.line,
            ) {
                needs.push(part);
            }
        }
    }

    fn apply_reverse_links(&self, needs: &mut [NeedDraft]) {
        if self.reverse_link_types.is_empty() {
            return;
        }
        let mut id_index: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, need) in needs.iter().enumerate() {
            id_index
                .entry(need.original_id.to_lowercase())
                .or_default()
                .push(index);
        }
        let reverse_links: Vec<(usize, String)> = needs
            .iter()
            .enumerate()
            .flat_map(|(index, need)| {
                self.option_links_for_types(&need.options, &self.reverse_link_types)
                    .into_iter()
                    .map(move |target| (index, target))
            })
            .collect();

        for (source_index, target) in reverse_links {
            let candidates = id_index.get(&target.to_lowercase());
            let Some(&[target_index]) = candidates.map(Vec::as_slice) else {
                continue;
            };
            if target_index == source_index {
                continue;
            }
            let placeholder = SpecificationItemId::new(String::new(), target, 0);
            if let Some(position) = needs[source_index]
                .item
                .covers
                .iter()
                .position(|id| *id == placeholder)
            {
                needs[source_index].item.covers.remove(position);
            } else {
                continue;
            }
            let source_id = needs[source_index].original_id.clone();
            let backlink = SpecificationItemId::new(String::new(), source_id, 0);
            if !needs[target_index].item.covers.contains(&backlink) {
                needs[target_index].item.covers.push(backlink);
            }
        }
    }

    fn apply_extensions(&self, needs: &mut [NeedDraft], extensions: &[NeedExtension]) {
        let original = needs.to_vec();
        let mut ordered: Vec<&NeedExtension> = extensions.iter().collect();
        ordered.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then(a.path.cmp(&b.path))
                .then(a.line.cmp(&b.line))
        });

        for extension in ordered {
            let matched: Vec<usize> = original
                .iter()
                .enumerate()
                .filter(|(_, need)| selector_matches(need, &extension.selector, &extension.path))
                .map(|(index, _)| index)
                .collect();
            for index in matched {
                let Some(need) = needs.get_mut(index) else {
                    continue;
                };
                let mut modified = false;
                for (raw_name, value) in &extension.options {
                    if matches!(raw_name.as_str(), "strict" | "extend_priority") {
                        continue;
                    }
                    let (operation, name) = if let Some(name) = raw_name.strip_prefix('+') {
                        ('+', name)
                    } else if let Some(name) = raw_name.strip_prefix('-') {
                        ('-', name)
                    } else {
                        ('=', raw_name.as_str())
                    };
                    match operation {
                        '+' => {
                            let entry = need.options.entry(name.to_string()).or_default();
                            if !entry.is_empty() && !value.is_empty() {
                                entry.push(',');
                            }
                            entry.push_str(value);
                        }
                        '-' => {
                            need.options.remove(name);
                        }
                        _ => {
                            need.options.insert(name.to_string(), value.clone());
                        }
                    }
                    modified = true;
                }
                if modified {
                    let modifications = need
                        .item
                        .attributes
                        .iter()
                        .find(|(name, _)| name == "modifications")
                        .and_then(|(_, value)| value.parse::<u32>().ok())
                        .unwrap_or(0)
                        + 1;
                    if let Some(rebuilt) = self.build_need(
                        &need.need_type,
                        &need.title,
                        need.options.clone(),
                        need.content.clone(),
                        need.path.clone(),
                        need.line,
                    ) {
                        let mut item = rebuilt.item;
                        item.attributes
                            .retain(|(name, _)| name != "modifications" && name != "is_modified");
                        item.attributes
                            .push(("is_modified".to_string(), "true".to_string()));
                        item.attributes
                            .push(("modifications".to_string(), modifications.to_string()));
                        need.item = item;
                        need.options = rebuilt.options;
                    }
                }
            }
        }
    }
}

impl Default for SphinxNeedsImporter {
    fn default() -> Self {
        Self::new()
    }
}

fn selector_matches(need: &NeedDraft, selector: &str, source_path: &Path) -> bool {
    let trimmed = selector.trim();
    if let Some(id) = trimmed.strip_prefix('<').and_then(|v| v.strip_suffix('>')) {
        return need.original_id.eq_ignore_ascii_case(id.trim());
    }
    let looks_like_filter =
        trimmed.contains(char::is_whitespace) || trimmed.contains(['(', '=', '\'', '"']);
    if !looks_like_filter {
        return need.original_id.eq_ignore_ascii_case(trimmed);
    }
    matches_filter(need, trimmed, source_path)
}

fn matches_filter(need: &NeedDraft, filter: &str, source_path: &Path) -> bool {
    let expression = filter
        .trim()
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(filter.trim());
    if expression.contains(" or ") {
        return expression
            .split(" or ")
            .any(|part| matches_filter(need, part, source_path));
    }
    if expression.contains(" and ") {
        return expression
            .split(" and ")
            .all(|part| matches_filter(need, part, source_path));
    }
    if expression == "c.this_doc()" {
        return need.path == source_path;
    }
    if let Some(rest) = expression.strip_prefix("c.this_doc() and ") {
        return need.path == source_path && matches_filter(need, rest, source_path);
    }

    let none_re = Regex::new(r#"^\s*([A-Za-z_][A-Za-z0-9_]*)\s+is\s+(not\s+)?None\s*$"#).unwrap();
    if let Some(captures) = none_re.captures(expression) {
        let present = !need_field(need, captures.get(1).unwrap().as_str()).is_empty();
        return if captures.get(2).is_some() {
            present
        } else {
            !present
        };
    }

    let comparison_re = Regex::new(
        r#"^\s*([A-Za-z_][A-Za-z0-9_]*)\s*(==|!=|>=|<=|>|<)\s*[\"']?([^\"']+?)[\"']?\s*$"#,
    )
    .unwrap();
    if let Some(captures) = comparison_re.captures(expression) {
        let field = captures.get(1).unwrap().as_str();
        let operator = captures.get(2).unwrap().as_str();
        let expected = captures.get(3).unwrap().as_str().trim();
        let actual = need_field(need, field);
        return match operator {
            "==" => actual.eq_ignore_ascii_case(expected),
            "!=" => !actual.eq_ignore_ascii_case(expected),
            ">=" | "<=" | ">" | "<" => {
                let left = actual.parse::<f64>().unwrap_or(f64::NAN);
                let right = expected.parse::<f64>().unwrap_or(f64::NAN);
                match operator {
                    ">=" => left >= right,
                    "<=" => left <= right,
                    ">" => left > right,
                    "<" => left < right,
                    _ => false,
                }
            }
            _ => false,
        };
    }

    let contains_re =
        Regex::new(r#"^\s*[\"']([^\"']+)[\"']\s+(not\s+)?in\s+([A-Za-z_][A-Za-z0-9_]*)\s*$"#)
            .unwrap();
    if let Some(captures) = contains_re.captures(expression) {
        let expected = captures.get(1).unwrap().as_str();
        let field = captures.get(3).unwrap().as_str();
        let contained = if matches!(field, "tags" | "links") {
            let values = split_list(need.options.get(field).map_or("", String::as_str));
            values.iter().any(|value| value == expected)
        } else {
            need_field(need, field).contains(expected)
        };
        return if captures.get(2).is_some() {
            !contained
        } else {
            contained
        };
    }
    if expression == "is_external" || expression == "is_imported" {
        return need
            .options
            .get(expression)
            .is_some_and(|value| is_true(value));
    }
    false
}

fn need_field(need: &NeedDraft, field: &str) -> String {
    match field {
        "id" => need.original_id.clone(),
        "type" | "type_name" => need.need_type.clone(),
        "title" => need.title.clone(),
        "status" => need.options.get("status").cloned().unwrap_or_default(),
        "docname" => need.path.to_string_lossy().to_string(),
        "is_external" | "is_imported" => need
            .options
            .get(field)
            .cloned()
            .unwrap_or_else(|| "False".to_string()),
        _ => need.options.get(field).cloned().unwrap_or_default(),
    }
}

fn resolve_import(
    import: &NeedImport,
    documents: &HashMap<PathBuf, &String>,
    source_root: &Path,
) -> Option<(PathBuf, String)> {
    let source = import.source.trim();
    if source.starts_with("http://") || source.starts_with("https://") {
        log::warn!(
            "Remote needimport requires a local needs.json mirror: {}",
            source
        );
        return None;
    }
    let source_path = source.strip_prefix("file://").unwrap_or(source);
    let path = if source_path.starts_with('/') && !source_path.starts_with("//") {
        source_root.join(source_path.trim_start_matches('/'))
    } else if Path::new(source_path).is_absolute() {
        PathBuf::from(source_path)
    } else {
        import
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(source_path)
    };
    let normalized = normalize_path(&path);
    if let Some(content) = documents.get(&normalized) {
        return Some((normalized, (*content).clone()));
    }
    fs::read_to_string(&path)
        .ok()
        .map(|content| (normalized, content))
}

fn prefix_record_links(value: &str, record_ids: &HashSet<&str>, prefix: &str) -> String {
    if prefix.is_empty() {
        return value.to_string();
    }
    split_list(value)
        .into_iter()
        .map(|link| {
            let clean = clean_link_target(&link);
            if record_ids.contains(clean.as_str()) {
                link.replacen(&clean, &format!("{}{}", prefix, clean), 1)
            } else {
                link
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_rst_body(lines: &[&str], directive_indent: usize) -> (Options, Vec<String>) {
    let option_re = Regex::new(r"^\s*:([+-]?[A-Za-z][A-Za-z0-9_-]*):(?:\s*(.*))?$").unwrap();
    let mut options = Options::new();
    let mut body = Vec::new();
    let mut in_options = true;
    let mut last_option: Option<String> = None;
    let mut option_indent = None;

    for line in lines {
        if in_options {
            if let Some(captures) = option_re.captures(line) {
                let name = captures.get(1).unwrap().as_str().to_ascii_lowercase();
                option_indent.get_or_insert(indentation(line));
                let value = captures.get(2).map_or("", |value| value.as_str()).trim();
                options.insert(name.clone(), value.to_string());
                last_option = Some(name);
                continue;
            }
            if line.trim().is_empty() {
                if options.is_empty() {
                    continue;
                }
                in_options = false;
                continue;
            }
            if let Some(last) = &last_option {
                if indentation(line) > directive_indent + 3 {
                    let entry = options.entry(last.clone()).or_default();
                    if !entry.is_empty() {
                        entry.push(' ');
                    }
                    entry.push_str(line.trim());
                    continue;
                }
            }
            in_options = false;
        }
        body.push((*line).to_string());
    }
    (
        options,
        dedent_lines(
            trim_blank_lines(body),
            option_indent.unwrap_or(directive_indent + 3),
        ),
    )
}

fn parse_myst_body(lines: &[&str]) -> (Options, Vec<String>) {
    let option_re = Regex::new(r"^\s*:([+-]?[A-Za-z][A-Za-z0-9_-]*):(?:\s*(.*))?$").unwrap();
    let mut options = Options::new();
    let mut body = Vec::new();
    let mut in_options = true;
    for line in lines {
        if in_options {
            if let Some(captures) = option_re.captures(line) {
                options.insert(
                    captures.get(1).unwrap().as_str().to_ascii_lowercase(),
                    captures
                        .get(2)
                        .map_or("", |value| value.as_str())
                        .trim()
                        .to_string(),
                );
                continue;
            }
            if line.trim().is_empty() && options.is_empty() {
                continue;
            }
            in_options = false;
        }
        body.push((*line).to_string());
    }
    (options, trim_blank_lines(body))
}

fn rst_block_end(lines: &[&str], start: usize, indent: usize) -> usize {
    let mut index = start;
    while index < lines.len() {
        if !lines[index].trim().is_empty() && indentation(lines[index]) <= indent {
            break;
        }
        index += 1;
    }
    index
}

fn myst_block_end(lines: &[&str], start: usize, fence: &str) -> usize {
    let marker = fence.chars().next().unwrap_or('`');
    let minimum = fence.len();
    let mut index = start;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        let count = trimmed
            .chars()
            .take_while(|character| *character == marker)
            .count();
        if count >= minimum && trimmed.chars().all(|character| character == marker) {
            return index;
        }
        index += 1;
    }
    lines.len().saturating_sub(1)
}

fn trim_blank_lines(lines: Vec<String>) -> Vec<String> {
    let mut start = 0;
    let mut end = lines.len();
    while start < end && lines[start].trim().is_empty() {
        start += 1;
    }
    while end > start && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    lines[start..end].to_vec()
}

fn dedent_lines(lines: Vec<String>, amount: usize) -> Vec<String> {
    lines
        .iter()
        .map(|line| strip_indent(line, amount))
        .collect()
}

fn strip_indent(line: &str, amount: usize) -> String {
    let mut index = 0;
    for (removed, character) in line.chars().enumerate() {
        if removed >= amount || !character.is_whitespace() {
            break;
        }
        index += character.len_utf8();
    }
    line[index..].to_string()
}

fn indentation(line: &str) -> usize {
    line.chars()
        .take_while(|character| character.is_whitespace())
        .count()
}

fn is_metadata_option(name: &str, link_types: &HashSet<String>) -> bool {
    matches!(
        name,
        "id" | "status" | "tags" | "needs" | "type" | "is_imported" | "is_external"
    ) || link_types.contains(name)
        || name.ends_with("_needs")
        || name.ends_with("_links")
}

fn canonical_type(kind: &str) -> String {
    match kind.to_ascii_lowercase().as_str() {
        "requirement" => "req".to_string(),
        "implementation" => "impl".to_string(),
        other => other.to_string(),
    }
}

fn map_status(status: &str) -> ItemStatus {
    match status.to_ascii_lowercase().as_str() {
        "draft" => ItemStatus::Draft,
        "proposed" | "open" | "new" => ItemStatus::Proposed,
        "rejected" | "obsolete" | "deleted" => ItemStatus::Rejected,
        _ => ItemStatus::Approved,
    }
}

fn split_list(value: &str) -> Vec<String> {
    let mut values = Vec::new();
    let mut current = String::new();
    let mut bracket_depth = 0_u32;
    for character in value.chars() {
        match character {
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            ',' | ';' if bracket_depth == 0 => {
                if !current.trim().is_empty() {
                    values.push(current.trim().to_string());
                }
                current.clear();
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    if !current.trim().is_empty() {
        values.push(current.trim().to_string());
    }
    values
}

fn clean_link_target(target: &str) -> String {
    let trimmed = target.trim().trim_start_matches('<').trim_end_matches('>');
    let mut depth = 0_u32;
    let mut end = trimmed.len();
    for (index, character) in trimmed.char_indices() {
        match character {
            '[' if depth == 0 => {
                end = index;
                break;
            }
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    trimmed[..end].trim().to_string()
}

fn json_option_value(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(value) => Some(value.to_string()),
        Value::Array(values) => Some(
            values
                .iter()
                .filter_map(json_option_value)
                .collect::<Vec<_>>()
                .join(","),
        ),
        _ => None,
    }
}

fn normalize_name(id: &str) -> String {
    let normalized: String = id
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '-'
            }
        })
        .collect();
    let normalized = normalized.trim_matches('-');
    if normalized.is_empty() {
        "need".to_string()
    } else {
        normalized.to_string()
    }
}

fn first_sentence(content: &str) -> String {
    let text = content.split_whitespace().collect::<Vec<_>>().join(" ");
    text.find(['.', '!', '?'])
        .map(|index| text[..=index].to_string())
        .unwrap_or(text)
}

fn stable_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn is_true(value: &str) -> bool {
    value.is_empty() || matches!(value.to_ascii_lowercase().as_str(), "true" | "yes" | "1")
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
}

fn is_sphinx_file(path: &Path) -> bool {
    matches!(
        extension(path).as_deref(),
        Some("rst" | "md" | "markdown" | "json")
    )
}

fn is_excluded(path: &Path) -> bool {
    path.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|name| matches!(name, ".git" | "target" | "node_modules" | "_build"))
    })
}

fn common_document_root(documents: &[(PathBuf, String)]) -> PathBuf {
    let mut root = documents
        .first()
        .and_then(|(path, _)| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    for (path, _) in documents.iter().skip(1) {
        while !path.starts_with(&root) && root.pop() {}
    }
    root
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    // [utest->req~sphinx-needs-source-import~1]
    // [utest->dsn~sphinx-needs-importer~1]
    #[test]
    fn parses_rst_need_metadata_links_and_extend() {
        let importer = SphinxNeedsImporter::new();
        let items = importer
            .parse_rst(
                r#".. req:: Parent requirement
   :id: REQ_001
   :status: open
   :tags: safety;base

   Parent text.

.. impl:: Implementation
   :id: IMPL_001
   :links: REQ_001
   :needs: utest
   :priority: high

   Implementation text.

.. needextend:: REQ_001
   :status: approved
   :+tags: reviewed
"#,
                Path::new("docs/requirements.rst"),
            )
            .unwrap();
        assert_eq!(items.len(), 2);
        let parent = items.iter().find(|item| item.id.name == "REQ_001").unwrap();
        assert_eq!(parent.status, ItemStatus::Approved);
        assert_eq!(parent.tags, vec!["safety", "base", "reviewed"]);
        let implementation = items
            .iter()
            .find(|item| item.id.name == "IMPL_001")
            .unwrap();
        assert_eq!(implementation.covers[0].name, "REQ_001");
        assert!(implementation
            .attributes
            .contains(&("priority".to_string(), "high".to_string())));
    }

    #[test]
    fn parses_myst_qualified_custom_need() {
        let importer = SphinxNeedsImporter::new();
        let items = importer
            .parse_myst(
                r#"```{need:safety} Safe stop
:id: SAFE_001
:status: approved
:links: REQ_001[status=="approved"]

The system shall stop safely.
```
"#,
                Path::new("docs/safety.md"),
            )
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id.artifact_type, "safety");
        assert_eq!(items[0].id.name, "SAFE_001");
        assert_eq!(items[0].covers[0].name, "REQ_001");
    }

    #[test]
    fn parses_needs_json_with_internal_prefixes() {
        let importer = SphinxNeedsImporter::new();
        let documents = vec![
            (
                PathBuf::from("docs/index.rst"),
                ".. needimport:: /supplier.json\n   :id_prefix: SUP_\n".to_string(),
            ),
            (
                PathBuf::from("docs/supplier.json"),
                r#"{
                  "current_version": "1.0",
                  "versions": {"1.0": {"needs": {
                    "REQ_1": {"type": "req", "title": "Supplier req", "content": "Text"},
                    "TEST_1": {"type": "test", "title": "Supplier test", "links": ["REQ_1"]}
                  }}}
                }"#
                .to_string(),
            ),
        ];
        let items = importer.parse_documents(&documents).unwrap();
        assert_eq!(items.len(), 2);
        let test = items
            .iter()
            .find(|item| item.id.name == "SUP_TEST_1")
            .unwrap();
        assert_eq!(test.covers[0].name, "SUP_REQ_1");
    }

    #[test]
    fn reverses_configured_incoming_link_fields() {
        let mut config = Config::empty();
        config.sphinx_link_types.push("satisfied_by".to_string());
        config
            .sphinx_reverse_link_types
            .push("satisfied_by".to_string());
        let items = SphinxNeedsImporter::with_config(&config)
            .parse_rst(
                r#".. comp_req:: Component requirement
   :id: REQ_1
   :satisfied_by: COMP_1

.. comp:: Component
   :id: COMP_1
"#,
                Path::new("docs/score.rst"),
            )
            .unwrap();
        let requirement = items.iter().find(|item| item.id.name == "REQ_1").unwrap();
        let component = items.iter().find(|item| item.id.name == "COMP_1").unwrap();
        assert!(requirement.covers.is_empty());
        assert_eq!(component.covers[0].name, "REQ_1");
    }

    #[test]
    fn honors_configured_spec_exclusions() {
        let temp = tempfile::tempdir().unwrap();
        let fixtures = temp.path().join("process/fixtures");
        fs::create_dir_all(&fixtures).unwrap();
        fs::write(
            temp.path().join("process/real.rst"),
            ".. std_req:: Real\n   :id: REAL_1\n",
        )
        .unwrap();
        fs::write(
            fixtures.join("duplicate.rst"),
            ".. std_req:: Fixture\n   :id: FIXTURE_1\n",
        )
        .unwrap();
        let mut config = Config::empty();
        config.exclude_patterns = vec!["**/fixtures/**".to_string()];
        let items = SphinxNeedsImporter::with_config(&config)
            .import_from_directory(temp.path())
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id.name, "REAL_1");
    }

    #[test]
    fn matches_score_filters_and_normalizes_content_and_version() {
        let items = SphinxNeedsImporter::new()
            .parse_rst(
                r#".. aou_req:: Score requirement
    :id: aou_req__score_1
    :version: 01

    First content line.
    Second content line.

.. needextend:: c.this_doc() and docname is not None and is_external == False and "__score_" in id
    :+tags: score
"#,
                Path::new("docs/score.rst"),
            )
            .unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            item.description.as_deref(),
            Some("First content line.\nSecond content line.")
        );
        assert_eq!(item.tags, vec!["score"]);
        assert!(item
            .attributes
            .contains(&("version".to_string(), "1".to_string())));
        assert!(item
            .attributes
            .contains(&("modifications".to_string(), "1".to_string())));
    }

    #[test]
    fn preserves_content_indent_relative_to_option_block() {
        let items = SphinxNeedsImporter::new()
            .parse_rst(
                ".. req:: Indented\n   :id: REQ_INDENT\n\n    First line.\n    Second line.\n",
                Path::new("docs/indent.rst"),
            )
            .unwrap();
        assert_eq!(
            items[0].description.as_deref(),
            Some("First line.\n Second line.")
        );
    }

    #[test]
    fn generated_id_is_stable_and_parts_are_preserved() {
        let importer = SphinxNeedsImporter::new();
        let source = r#".. req::
   :title_from_content:

   The first sentence is the title. More detail with :np:`(p1) a part`.
"#;
        let first = importer.parse_rst(source, Path::new("a.rst")).unwrap();
        let second = importer.parse_rst(source, Path::new("b.rst")).unwrap();
        assert_eq!(first[0].id, second[0].id);
        assert!(first.iter().any(|item| item.id.artifact_type == "part"));
    }
}
