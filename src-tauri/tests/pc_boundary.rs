//! The walls between the shell's modules — read from the sources of `src/`, parsed, so comments and strings do not count.
//!
//! Between the shared code and the two folders `pc` and `mobile`:
//! - `desktop` and `mobile` stand in a `cfg` (attribute, `cfg_attr`, `cfg!`, `cfg_select!`, also inside a macro's tokens) in `lib.rs` only: on the two `mod` lines and on and in `run`. Test code included.
//! - Production code outside the two folders names no path into them; in `lib.rs` only the body of `run` does, so nothing is re-exported. Code compiled for tests only may name them: items under `cfg(test)`, the modules declared under it, and the files reached only through those.
//!
//! Between the top-level modules, in production code: `layout` imports only the modules in [`LAYOUT_IMPORTS`], and no modules import each other in a circle.
//!
//! For both walls:
//! - Followed: grouped, relative, renamed and glob `use`, `#[path]`, and the tokens inside macros. A path through a re-export or a rename in another module counts for every module it passes: the one written and the one it ends in.
//! - A name taken from the crate root itself — a glob (`use super::*` in a top-level module), a root item — hides which module it means, so it is a break of the second wall.
//! - Not seen: `include!`, and a path a macro puts together from its arguments (the Android build catches those where a side is named); where a name comes from that another module re-exports by a glob (the path counts for the written module only), or that a glob brings in from a module re-exporting it by name (`use crate::a::*; C::go()` counts for `a` only); a module path inside an attribute's string (`#[serde(with = "crate::c")]`); a method called on a type whose `impl` stands in another module.
// ADR-0551 · ADR-0155

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{Attribute, Item, Meta, UseTree};

/// The two folders, as modules of the crate root, each with the `cfg` name that compiles it.
const SIDES: [(&str, &str); 2] = [("pc", "desktop"), ("mobile", "mobile")];
/// The shell's library as another crate names it (`main.rs`, the tests).
const LIB_NAME: &str = "engram_dashboard_lib";
const LIB: &str = "lib.rs";

/// The top-level modules `layout` may import, each with its reason. It holds the window, tab and slot model that the rest of the shell builds on, so a new entry must know nothing of the rest either.
const LAYOUT_IMPORTS: [(&str, &str); 4] = [
    (
        "library_path",
        "the library screens' state holds library paths",
    ),
    (
        "terminals",
        "which of the daemon's terminals are gone decides which slots are emptied and which closes are told",
    ),
    (
        "ui_text",
        "automatic tab names use its words, in the model's language",
    ),
    ("ui_theme", "a window's own theme is part of the model"),
];

type Sources = BTreeMap<String, String>;
type ModPath = Vec<String>;

/// `r#pc` is the same name as `pc`.
fn plain(name: &proc_macro2::Ident) -> String {
    name.to_string().trim_start_matches("r#").to_owned()
}

fn is_side(name: &str) -> bool {
    SIDES.iter().any(|(side, _)| *side == name)
}

fn is_side_cfg(name: &str) -> bool {
    SIDES.iter().any(|(_, cfg)| *cfg == name)
}

// ── Reading `cfg`s ──────────────────────────────────────────────────────────────────────────

/// Whether an item under this `cfg` predicate exists in test builds only.
fn only_in_tests(predicate: &Meta) -> bool {
    match predicate {
        Meta::Path(path) => path.is_ident("test"),
        Meta::List(list) => {
            let Ok(inner) = list.parse_args_with(
                syn::punctuated::Punctuated::<Meta, syn::Token![,]>::parse_terminated,
            ) else {
                return false;
            };
            if list.path.is_ident("all") {
                inner.iter().any(only_in_tests)
            } else {
                list.path.is_ident("any") && !inner.is_empty() && inner.iter().all(only_in_tests)
            }
        }
        Meta::NameValue(_) => false,
    }
}

/// `#[cfg(test)]` in any form, or a test function's own attribute (`#[test]`, `#[tokio::test]`).
fn marks_test_code(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| {
        if attr.path().is_ident("cfg") {
            return attr.parse_args::<Meta>().is_ok_and(|p| only_in_tests(&p));
        }
        attr.path()
            .segments
            .last()
            .is_some_and(|s| s.ident == "test")
    })
}

/// The side names in a `cfg` predicate's tokens. A `key = "value"` holds a string, never an identifier.
fn side_names_in_predicate(tokens: TokenStream, out: &mut Vec<(String, usize)>) {
    for token in tokens {
        match token {
            TokenTree::Ident(id) if is_side_cfg(&id.to_string()) => {
                out.push((id.to_string(), id.span().start().line));
            }
            TokenTree::Group(group) => side_names_in_predicate(group.stream(), out),
            _ => {}
        }
    }
}

/// The side names in every `cfg` written in `tokens` — an attribute's inside, or a macro's arguments or body. `in_attribute`: the tokens stand inside `#[…]`, where `cfg(…)` needs no `!`.
fn side_names_in_cfgs(tokens: TokenStream, in_attribute: bool, out: &mut Vec<(String, usize)>) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let punct =
        |i: usize, c: char| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == c);
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(group) => {
                let attribute = group.delimiter() == Delimiter::Bracket
                    && i > 0
                    && (punct(i - 1, '#') || (i > 1 && punct(i - 1, '!') && punct(i - 2, '#')));
                side_names_in_cfgs(group.stream(), in_attribute || attribute, out);
            }
            TokenTree::Ident(id) => {
                let bang = punct(i + 1, '!');
                let Some(TokenTree::Group(args)) = tokens.get(i + 1 + usize::from(bang)) else {
                    continue;
                };
                match id.to_string().as_str() {
                    "cfg" if bang || in_attribute => side_names_in_predicate(args.stream(), out),
                    "cfg_attr" if in_attribute => {
                        let predicate = args.stream().into_iter().take_while(
                            |t| !matches!(t, TokenTree::Punct(p) if p.as_char() == ','),
                        );
                        side_names_in_predicate(predicate.collect(), out);
                    }
                    "cfg_select" if bang => side_names_in_arms(args.stream(), out),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

/// The predicates of `cfg_select! { <predicate> => <arm> … }`; the arms themselves are walked as tokens by the caller.
fn side_names_in_arms(tokens: TokenStream, out: &mut Vec<(String, usize)>) {
    let mut predicate: Vec<TokenTree> = Vec::new();
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        let arrow = matches!(&token, TokenTree::Punct(p) if p.as_char() == '=')
            && matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '>');
        if !arrow {
            predicate.push(token);
            continue;
        }
        side_names_in_predicate(predicate.drain(..).collect(), out);
        tokens.next();
        if !matches!(tokens.next(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace)
        {
            for token in tokens.by_ref() {
                if matches!(&token, TokenTree::Punct(p) if p.as_char() == ',') {
                    break;
                }
            }
        }
    }
}

// ── The module tree ────────────────────────────────────────────────────────────────────────

/// One module as the walk reached it.
struct Module {
    path: ModPath,
    file: String,
    attrs: Vec<Attribute>,
    items: Vec<Item>,
    /// Reached only through `cfg(test)`.
    test_only: bool,
}

/// The names each module declares: its child modules, and what its `use`s bring in under which name.
#[derive(Default)]
struct Names {
    children: BTreeSet<(ModPath, String)>,
    renames: BTreeMap<(ModPath, String), Vec<String>>,
}

struct Tree {
    modules: Vec<Module>,
    names: Names,
    reached: BTreeSet<String>,
    problems: Vec<String>,
}

fn join(dir: &str, rest: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rest.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

fn folder_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// The folder where the files of a file's child modules lie.
fn child_folder(file: &str) -> String {
    let name = file.rsplit('/').next().unwrap_or(file);
    if ["lib.rs", "main.rs", "mod.rs"].contains(&name) {
        folder_of(file).to_owned()
    } else {
        file.trim_end_matches(".rs").to_owned()
    }
}

fn path_attribute(attrs: &[Attribute]) -> Option<String> {
    attrs.iter().find_map(|attr| match &attr.meta {
        Meta::NameValue(nv) if nv.path.is_ident("path") => match &nv.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(s),
                ..
            }) => Some(s.value()),
            _ => None,
        },
        _ => None,
    })
}

impl Tree {
    /// `sources` = file text by path relative to `src/` with `/` separators; `roots` = the crate roots among them.
    fn of(sources: &Sources, roots: &[&str]) -> Self {
        let mut tree = Self {
            modules: Vec::new(),
            names: Names::default(),
            reached: BTreeSet::new(),
            problems: Vec::new(),
        };
        for root in roots {
            tree.file(sources, root, Vec::new(), child_folder(root), false);
        }
        for file in sources.keys().filter(|f| !tree.reached.contains(*f)) {
            tree.problems.push(format!(
                "{file}: no `mod` line leads to this file, so nothing checks it"
            ));
        }
        tree
    }

    fn file(&mut self, sources: &Sources, file: &str, path: ModPath, dir: String, test: bool) {
        self.reached.insert(file.to_owned());
        let parsed = match syn::parse_file(&sources[file]) {
            Ok(parsed) => parsed,
            Err(e) => {
                self.problems.push(format!("{file}: does not parse: {e}"));
                return;
            }
        };
        let test = test || marks_test_code(&parsed.attrs);
        self.module(sources, file, path, dir, parsed.attrs, parsed.items, test);
    }

    #[allow(clippy::too_many_arguments)]
    fn module(
        &mut self,
        sources: &Sources,
        file: &str,
        path: ModPath,
        dir: String,
        attrs: Vec<Attribute>,
        items: Vec<Item>,
        test_only: bool,
    ) {
        let mut own = Vec::new();
        for item in items {
            let Item::Mod(module) = item else {
                own.push(item);
                continue;
            };
            let name = plain(&module.ident);
            self.names.children.insert((path.clone(), name.clone()));
            let test = test_only || marks_test_code(&module.attrs);
            let mut child = path.clone();
            child.push(name.clone());
            // The declaration stays with the parent, for its attributes.
            let mut declaration = module.clone();
            declaration.content = None;
            own.push(Item::Mod(declaration));
            if let Some((_, items)) = module.content {
                let dir = join(&dir, &name);
                self.module(sources, file, child, dir, Vec::new(), items, test);
                continue;
            }
            let candidates = match path_attribute(&module.attrs) {
                Some(given) => vec![join(folder_of(file), &given)],
                None => vec![
                    join(&dir, &format!("{name}.rs")),
                    join(&dir, &format!("{name}/mod.rs")),
                ],
            };
            match candidates.iter().find(|c| sources.contains_key(*c)) {
                Some(found) => {
                    if in_side_folder(found) && !child.first().is_some_and(|m| is_side(m)) && !test
                    {
                        self.problems.push(format!(
                            "{file}:{}: `mod {name}` loads {found}",
                            module.ident.span().start().line
                        ));
                    }
                    self.file(sources, found, child, child_folder(found), test);
                }
                None => self
                    .problems
                    .push(format!("{file}: `mod {name}` has no file ({candidates:?})")),
            }
        }
        for item in &own {
            RenameReader {
                module: &path,
                names: &mut self.names,
            }
            .visit_item(item);
        }
        self.modules.push(Module {
            path,
            file: file.to_owned(),
            attrs,
            items: own,
            test_only,
        });
    }
}

fn in_side_folder(file: &str) -> bool {
    file.split_once('/').is_some_and(|(top, _)| is_side(top))
}

/// Every leaf of a `use` tree as (path, the name it gets here, line); a glob ends in `*` and names nothing.
fn use_leaves(
    tree: &UseTree,
    prefix: &[String],
    out: &mut Vec<(Vec<String>, Option<String>, usize)>,
) {
    let with = |name: &syn::Ident| {
        let mut path = prefix.to_vec();
        // `{self}` is the path before the braces.
        if name != "self" || prefix.is_empty() {
            path.push(plain(name));
        }
        path
    };
    match tree {
        UseTree::Path(p) => use_leaves(&p.tree, &with(&p.ident), out),
        UseTree::Group(g) => g.items.iter().for_each(|t| use_leaves(t, prefix, out)),
        UseTree::Name(n) => {
            let path = with(&n.ident);
            let name = path.last().cloned();
            out.push((path, name, n.ident.span().start().line));
        }
        UseTree::Rename(r) => out.push((
            with(&r.ident),
            Some(plain(&r.rename)),
            r.ident.span().start().line,
        )),
        UseTree::Glob(g) => {
            let mut path = prefix.to_vec();
            path.push("*".to_owned());
            out.push((path, None, g.star_token.spans[0].start().line));
        }
    }
}

/// Fills [`Names::renames`]. A `use` inside a function counts for its whole module: that can only make the check stricter.
struct RenameReader<'a> {
    module: &'a ModPath,
    names: &'a mut Names,
}

impl<'ast> Visit<'ast> for RenameReader<'_> {
    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut leaves = Vec::new();
        use_leaves(&item.tree, &[], &mut leaves);
        for (path, name, _) in leaves {
            if let Some(name) = name {
                self.names.renames.insert((self.module.clone(), name), path);
            }
        }
    }

    fn visit_item_extern_crate(&mut self, item: &'ast syn::ItemExternCrate) {
        if let ("self", Some((_, name))) = (item.ident.to_string().as_str(), &item.rename) {
            self.names.renames.insert(
                (self.module.clone(), name.to_string()),
                vec!["crate".to_owned()],
            );
        }
    }
}

impl Names {
    /// `path` as written in `module`, from the crate root; `None` = outside this crate, or a name this check does not know.
    /// `through` gets the first name from the crate root of every place the path passes, re-exports on the way included.
    fn resolve(
        &self,
        module: &ModPath,
        path: &[String],
        through: &mut BTreeSet<String>,
    ) -> Option<ModPath> {
        // A rename can point at another one; a cycle ends here.
        self.resolve_within(module, path, 16, through)
    }

    fn resolve_within(
        &self,
        module: &ModPath,
        path: &[String],
        left: u8,
        through: &mut BTreeSet<String>,
    ) -> Option<ModPath> {
        let left = left.checked_sub(1)?;
        let (first, mut rest) = path.split_first()?;
        let mut at = match first.as_str() {
            "crate" | LIB_NAME => Vec::new(),
            "self" | "super" => {
                let ups = path.iter().take_while(|p| *p == "self" || *p == "super");
                let (steps, supers) = ups.fold((0, 0), |(all, supers), p| {
                    (all + 1, supers + usize::from(p == "super"))
                });
                rest = &path[steps..];
                module[..module.len().saturating_sub(supers)].to_vec()
            }
            name => {
                let here = (module.clone(), name.to_owned());
                if let Some(target) = self.renames.get(&here) {
                    // `use pc::x as pc` style self-references read as the bare name below.
                    if target.first().map(String::as_str) != Some(name) {
                        self.resolve_within(module, target, left, through)?
                    } else {
                        return None;
                    }
                } else if self.children.contains(&here) {
                    let mut at = module.clone();
                    at.push(name.to_owned());
                    at
                } else if is_side(name) && !rest.is_empty() {
                    // Not declared here, so a glob (`use super::*`) brought it in: nothing else in this crate has the name.
                    vec![name.to_owned()]
                } else {
                    return None;
                }
            }
        };
        through.extend(at.first().cloned());
        // Step into each module, so a rename made in one of them is followed too.
        for (i, name) in rest.iter().enumerate() {
            if let Some(target) = self.renames.get(&(at.clone(), name.clone())) {
                if let Some(mut found) = self.resolve_within(&at, target, left, through) {
                    found.extend(rest[i + 1..].iter().cloned());
                    let absolute: Vec<String> =
                        std::iter::once("crate".to_owned()).chain(found).collect();
                    return self.resolve_within(&Vec::new(), &absolute, left, through);
                }
            }
            at.push(name.clone());
            through.extend(at.first().cloned());
        }
        Some(at)
    }

    /// The top-level modules `path` leads through, plus a name it takes from the crate root itself (`*` for a glob).
    fn passes(&self, module: &ModPath, path: &[String]) -> BTreeSet<String> {
        let mut through = BTreeSet::new();
        self.resolve(module, path, &mut through);
        through
    }

    fn leads_into_a_side(&self, module: &ModPath, path: &[String]) -> bool {
        self.passes(module, path).iter().any(|name| is_side(name))
    }
}

/// Every `a::b::c` in macro tokens, with `{…}` groups after `::` spread as in a `use`; (path, line).
fn token_paths(tokens: TokenStream, out: &mut Vec<(Vec<String>, usize)>) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let mut i = 0;
    while i < tokens.len() {
        match &tokens[i] {
            TokenTree::Ident(id) => {
                let line = id.span().start().line;
                i = token_path(&tokens, i, &[], line, out);
            }
            TokenTree::Group(group) => {
                token_paths(group.stream(), out);
                i += 1;
            }
            _ => i += 1,
        }
    }
}

/// Reads the path that starts at the identifier `tokens[i]` and answers the index behind it.
fn token_path(
    tokens: &[TokenTree],
    mut i: usize,
    prefix: &[String],
    line: usize,
    out: &mut Vec<(Vec<String>, usize)>,
) -> usize {
    let colon = |i: usize| matches!(tokens.get(i), Some(TokenTree::Punct(p)) if p.as_char() == ':');
    let mut path = prefix.to_vec();
    while let Some(TokenTree::Ident(id)) = tokens.get(i) {
        if id != "self" || path.is_empty() {
            path.push(plain(id));
        }
        i += 1;
        if !(colon(i) && colon(i + 1)) {
            break;
        }
        match tokens.get(i + 2) {
            Some(TokenTree::Ident(_)) => i += 2,
            Some(TokenTree::Group(group)) if group.delimiter() == Delimiter::Brace => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                for part in inner.split(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == ','))
                {
                    match part.first() {
                        Some(TokenTree::Ident(id)) => {
                            token_path(part, 0, &path, id.span().start().line, out);
                        }
                        Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
                            let mut glob = path.clone();
                            glob.push("*".to_owned());
                            out.push((glob, p.span().start().line));
                        }
                        _ => {}
                    }
                }
                return i + 3;
            }
            Some(TokenTree::Punct(p)) if p.as_char() == '*' => {
                path.push("*".to_owned());
                i += 3;
                break;
            }
            _ => break,
        }
    }
    out.push((path, line));
    i
}

// ── The check ──────────────────────────────────────────────────────────────────────────────

/// A path from one top-level module into another, or to a name of the crate root itself, in production code.
struct Import {
    from: String,
    to: String,
    place: String,
}

struct Check<'a> {
    names: &'a Names,
    module: &'a Module,
    /// Test code: only the `cfg` rule holds.
    test: bool,
    found: Vec<String>,
    imports: Vec<Import>,
}

impl Check<'_> {
    fn say(&mut self, line: usize, what: String) {
        self.found
            .push(format!("{}:{line}: {what}", self.module.file));
    }

    fn path(&mut self, path: &[String], line: usize) {
        let inside = self.module.path.first().is_some_and(|m| is_side(m));
        if !self.test && !inside && self.names.leads_into_a_side(&self.module.path, path) {
            self.say(line, format!("names `{}`", path.join("::")));
        }
        if !self.test {
            self.import(path, line);
        }
    }

    fn import(&mut self, path: &[String], line: usize) {
        let Some(from) = self.module.path.first() else {
            return;
        };
        for to in self.names.passes(&self.module.path, path) {
            if *from != to {
                self.imports.push(Import {
                    from: from.clone(),
                    to,
                    place: format!("{}:{line}", self.module.file),
                });
            }
        }
    }

    fn cfgs(&mut self, tokens: TokenStream, in_attribute: bool) {
        let mut names = Vec::new();
        side_names_in_cfgs(tokens, in_attribute, &mut names);
        for (name, line) in names {
            self.say(line, format!("`{name}` in a cfg"));
        }
    }

    fn tokens(&mut self, tokens: &TokenStream) {
        self.cfgs(tokens.clone(), false);
        let mut paths = Vec::new();
        token_paths(tokens.clone(), &mut paths);
        for (path, line) in paths {
            self.path(&path, line);
        }
    }

    fn under(&mut self, attrs: &[Attribute], walk: impl FnOnce(&mut Self)) {
        let before = self.test;
        self.test |= marks_test_code(attrs);
        walk(self);
        self.test = before;
    }
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for Check<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        self.under(item_attrs(item), |check| match item {
            Item::Verbatim(tokens) => check.tokens(tokens),
            _ => visit::visit_item(check, item),
        });
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attrs: &[Attribute] = match item {
            syn::ImplItem::Const(i) => &i.attrs,
            syn::ImplItem::Fn(i) => &i.attrs,
            syn::ImplItem::Type(i) => &i.attrs,
            syn::ImplItem::Macro(i) => &i.attrs,
            _ => &[],
        };
        self.under(attrs, |check| match item {
            syn::ImplItem::Verbatim(tokens) => check.tokens(tokens),
            _ => visit::visit_impl_item(check, item),
        });
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        match item {
            syn::TraitItem::Verbatim(tokens) => self.tokens(tokens),
            _ => visit::visit_trait_item(self, item),
        }
    }

    fn visit_field(&mut self, field: &'ast syn::Field) {
        self.under(&field.attrs, |check| visit::visit_field(check, field));
    }

    fn visit_field_value(&mut self, field: &'ast syn::FieldValue) {
        self.under(&field.attrs, |check| visit::visit_field_value(check, field));
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        self.under(&local.attrs, |check| visit::visit_local(check, local));
    }

    fn visit_expr_block(&mut self, block: &'ast syn::ExprBlock) {
        self.under(&block.attrs, |check| visit::visit_expr_block(check, block));
    }

    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        match expr {
            syn::Expr::Verbatim(tokens) => self.tokens(tokens),
            _ => visit::visit_expr(self, expr),
        }
    }

    fn visit_type(&mut self, ty: &'ast syn::Type) {
        match ty {
            syn::Type::Verbatim(tokens) => self.tokens(tokens),
            _ => visit::visit_type(self, ty),
        }
    }

    fn visit_attribute(&mut self, attr: &'ast Attribute) {
        let Meta::List(list) = &attr.meta else {
            return visit::visit_attribute(self, attr);
        };
        // Put back into the form `side_names_in_cfgs` reads: the attribute's name in front of its group.
        let name = list.path.segments.last().map(|s| s.ident.to_string());
        if let Some(name @ ("cfg" | "cfg_attr")) = name.as_deref() {
            let whole = TokenStream::from_iter([
                TokenTree::Ident(proc_macro2::Ident::new(
                    name,
                    proc_macro2::Span::call_site(),
                )),
                TokenTree::Group(proc_macro2::Group::new(
                    Delimiter::Parenthesis,
                    list.tokens.clone(),
                )),
            ]);
            self.cfgs(whole, true);
        }
        let mut paths = Vec::new();
        token_paths(list.tokens.clone(), &mut paths);
        for (path, line) in paths {
            self.path(&path, line);
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // The macro's own name and its arguments in one stream, so `cfg!(…)` reads as one.
        if let Some(name) = mac.path.get_ident() {
            let whole = TokenStream::from_iter([
                TokenTree::Ident(name.clone()),
                TokenTree::Punct(proc_macro2::Punct::new('!', proc_macro2::Spacing::Alone)),
                TokenTree::Group(proc_macro2::Group::new(
                    Delimiter::Parenthesis,
                    mac.tokens.clone(),
                )),
            ]);
            self.tokens(&whole);
        } else {
            self.tokens(&mac.tokens);
        }
        visit::visit_macro(self, mac);
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut leaves = Vec::new();
        use_leaves(&item.tree, &[], &mut leaves);
        for (path, _, line) in leaves {
            self.path(&path, line);
        }
        visit::visit_item_use(self, item);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let names: Vec<String> = path.segments.iter().map(|s| plain(&s.ident)).collect();
        if let Some(first) = path.segments.first() {
            self.path(&names, first.ident.span().start().line);
        }
        visit::visit_path(self, path);
    }
}

/// What `lib.rs` may do and no other file: the `mod` line of a side under exactly its own `cfg`, and `run`.
fn allowed_in_lib(item: &Item) -> bool {
    match item {
        Item::Fn(f) => f.sig.ident == "run",
        Item::Mod(m) => SIDES.iter().any(|(side, cfg)| {
            m.ident == side
                && m.attrs.iter().filter(|a| a.path().is_ident("cfg")).count() == 1
                && m.attrs.iter().all(|a| {
                    !a.path().is_ident("cfg_attr")
                        && (!a.path().is_ident("cfg")
                            || a.parse_args::<Meta>().is_ok_and(|p| {
                                p.path().is_ident(cfg) && p.require_path_only().is_ok()
                            }))
                })
        }),
        _ => false,
    }
}

/// Every module of `tree`, walked.
fn checks(tree: &Tree) -> impl Iterator<Item = Check<'_>> {
    tree.modules.iter().map(|module| {
        let mut check = Check {
            names: &tree.names,
            module,
            test: module.test_only,
            found: Vec::new(),
            imports: Vec::new(),
        };
        for attr in &module.attrs {
            check.visit_attribute(attr);
        }
        let is_lib_root = module.file == LIB && module.path.is_empty();
        for item in &module.items {
            if !(is_lib_root && allowed_in_lib(item)) {
                check.visit_item(item);
            }
        }
        check
    })
}

/// Every break of the rules about the two sides in `tree`.
fn breaks(tree: &Tree) -> Vec<String> {
    let mut found = tree.problems.clone();
    found.extend(checks(tree).flat_map(|check| check.found));
    found.sort();
    found.dedup();
    found
}

/// Which top-level module imports which, with the first place of each pair.
fn imports(tree: &Tree) -> BTreeMap<(String, String), String> {
    let mut pairs = BTreeMap::new();
    for import in checks(tree).flat_map(|check| check.imports) {
        pairs
            .entry((import.from, import.to))
            .or_insert(import.place);
    }
    pairs
}

/// The imports left when every module that nobody imports, or that imports nobody, is taken away again and again: none without a circle.
fn circles(mut pairs: BTreeMap<(String, String), String>) -> Vec<String> {
    loop {
        let before = pairs.len();
        let from: BTreeSet<String> = pairs.keys().map(|(from, _)| from.clone()).collect();
        let to: BTreeSet<String> = pairs.keys().map(|(_, to)| to.clone()).collect();
        pairs.retain(|(a, b), _| to.contains(a) && from.contains(b));
        if pairs.len() == before {
            break;
        }
    }
    pairs
        .into_iter()
        .map(|((from, to), place)| format!("{from} -> {to} ({place})"))
        .collect()
}

/// Every break of the circle rule in `tree`: a circle, and a name taken from the crate root itself, which could close one unseen.
fn circle_breaks(tree: &Tree) -> Vec<String> {
    let (modules, root): (BTreeMap<_, _>, BTreeMap<_, _>) = imports(tree)
        .into_iter()
        .partition(|((_, to), _)| tree.names.children.contains(&(Vec::new(), to.clone())));
    let mut found: Vec<String> = root
        .into_iter()
        .map(|((from, to), place)| format!("{from} names `{to}` of the crate root ({place})"))
        .collect();
    found.extend(circles(modules));
    found
}

fn rust_sources(dir: &Path, base: &Path, out: &mut Sources) {
    for entry in std::fs::read_dir(dir).expect("a source folder") {
        let path = entry.expect("a source entry").path();
        if path.is_dir() {
            rust_sources(&path, base, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let name = path
                .strip_prefix(base)
                .expect("below the base")
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(name, std::fs::read_to_string(&path).expect("a source file"));
        }
    }
}

fn shell_sources() -> Sources {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sources = Sources::new();
    rust_sources(&src, &src, &mut sources);
    sources
}

// ADR-0551
#[test]
fn the_shell_names_its_sides_only_where_it_may() {
    let tree = Tree::of(&shell_sources(), &[LIB, "main.rs"]);
    assert_eq!(breaks(&tree), Vec::<String>::new());

    // The walk went where it had to: both sides, the shared start-up as production, and test files as test code.
    let as_production = |file: &str| {
        let mut modules = tree.modules.iter().filter(|m| m.file == file).peekable();
        assert!(modules.peek().is_some(), "{file} was not reached");
        modules.any(|m| !m.test_only)
    };
    for file in ["pc/run.rs", "mobile/mod.rs", "shell.rs", "main.rs"] {
        assert!(as_production(file), "{file}");
    }
    assert!(!as_production("daemon_client/connection/tests.rs"));
}

// ADR-0155
#[test]
fn the_layout_imports_only_the_modules_below_it() {
    let pairs = imports(&Tree::of(&shell_sources(), &[LIB, "main.rs"]));
    let found: BTreeMap<&str, &String> = pairs
        .iter()
        .filter(|((from, _), _)| from == "layout")
        .map(|((_, to), place)| (to.as_str(), place))
        .collect();
    let allowed: BTreeSet<&str> = LAYOUT_IMPORTS.iter().map(|(name, _)| *name).collect();

    let more: Vec<_> = found
        .iter()
        .filter(|(to, _)| !allowed.contains(*to))
        .collect();
    assert!(more.is_empty(), "not in LAYOUT_IMPORTS: {more:?}");
    let unused: Vec<_> = allowed
        .iter()
        .filter(|to| !found.contains_key(*to))
        .collect();
    assert!(unused.is_empty(), "take out of LAYOUT_IMPORTS: {unused:?}");
}

// ADR-0155
#[test]
fn no_top_level_modules_import_each_other_in_a_circle() {
    let tree = Tree::of(&shell_sources(), &[LIB, "main.rs"]);
    // The walk saw the shell: the command table stands on the layout.
    assert!(imports(&tree).contains_key(&("bus".to_owned(), "layout".to_owned())));
    assert_eq!(circle_breaks(&tree), Vec::<String>::new());
}

#[test]
fn a_planted_import_is_seen_in_every_form_and_a_circle_is_found() {
    let shell = |files: &[(&str, &str)]| {
        let mut sources: Sources = [
            (LIB, "mod a;\nmod b;\nmod c;\n"),
            ("a.rs", ""),
            ("b.rs", "pub struct B;"),
            ("c.rs", "use crate::b::B;"),
        ]
        .map(|(file, text)| (file.to_owned(), text.to_owned()))
        .into();
        for (file, text) in files {
            sources.insert((*file).to_owned(), (*text).to_owned());
        }
        Tree::of(&sources, &[LIB])
    };
    let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());

    // No circle: `c` and `a` both stand on `b`.
    let kept = shell(&[("a.rs", "use crate::{b::B, c};")]);
    assert_eq!(
        imports(&kept).keys().cloned().collect::<Vec<_>>(),
        [pair("a", "b"), pair("a", "c"), pair("c", "b")]
    );
    assert_eq!(circle_breaks(&kept), Vec::<String>::new());

    for text in [
        "use crate::c;",
        "use super::c::C;",
        "use crate::{b, c::{C}};",
        "use crate as root; fn f() { root::c::go() }",
        "fn f() { crate::c::go() }",
        "fn f() { println!(\"{}\", crate::c::go()) }",
        "impl crate::c::Go for X {}",
        "mod inner { use super::super::c::C; }",
    ] {
        // `b` → `c` → `b`; `a` only looks on.
        let tree = shell(&[("a.rs", "use crate::b::B;"), ("b.rs", text)]);
        assert_eq!(
            circle_breaks(&tree),
            ["b -> c (b.rs:1)", "c -> b (c.rs:1)"],
            "{text}"
        );
    }
    // A circle over three modules.
    let three = shell(&[("a.rs", "use crate::c;"), ("b.rs", "use crate::a;")]);
    assert_eq!(circle_breaks(&three).len(), 3);

    // Through a re-export, the module written and the module it ends in both count.
    let through = shell(&[
        ("a.rs", "pub use crate::c::C; use crate::b::B;"),
        ("b.rs", "use crate::a::C;"),
        ("c.rs", "pub struct C;"),
    ]);
    assert_eq!(
        imports(&through).keys().cloned().collect::<Vec<_>>(),
        [
            pair("a", "b"),
            pair("a", "c"),
            pair("b", "a"),
            pair("b", "c")
        ]
    );
    assert_eq!(
        circle_breaks(&through),
        ["a -> b (a.rs:1)", "b -> a (b.rs:1)"]
    );

    // A name taken from the crate root itself does not say its module.
    for text in [
        "use super::*;",
        "use crate::*;",
        "use crate::{b, *};",
        "use crate as root; use root::*;",
        "mod inner { use super::super::*; }",
        "macro_rules! m { () => { use crate::*; } }",
        "macro_rules! m { () => { use crate::{b, *}; } }",
    ] {
        assert_eq!(
            circle_breaks(&shell(&[("b.rs", text)])),
            ["b names `*` of the crate root (b.rs:1)"],
            "{text}"
        );
    }
    assert_eq!(
        circle_breaks(&shell(&[
            (LIB, "mod a;\nmod b;\nmod c;\npub use c::*;\n"),
            ("b.rs", "use crate::C;"),
        ])),
        ["b names `C` of the crate root (b.rs:1)"]
    );

    // Test code may import upward.
    let tests = shell(&[(
        "b.rs",
        "#[cfg(test)] use crate::c; #[cfg(test)] mod tests { use crate::c::C; }",
    )]);
    assert_eq!(circle_breaks(&tests), Vec::<String>::new());
}

/// A small shell that keeps the rules, with `changes` laid over it.
fn planted(changes: &[(&str, &str)]) -> Vec<String> {
    let mut sources: Sources = [
        (
            LIB,
            "mod shared;\nmod other { pub mod deep; }\n#[cfg(mobile)]\nmod mobile;\n#[cfg(desktop)]\npub mod pc;\n\
             #[cfg_attr(mobile, tauri::mobile_entry_point)]\npub fn run() {\n    #[cfg(desktop)]\n    pc::run();\n    #[cfg(mobile)]\n    mobile::run();\n}\n",
        ),
        ("shared.rs", ""),
        ("other/deep.rs", ""),
        ("pc/mod.rs", "pub mod tray;\npub fn run() { crate::pc::tray::go(); }\n"),
        ("pc/tray.rs", "use super::run;\npub fn go() {}\n"),
        ("mobile/mod.rs", "pub fn run() {}\n"),
    ]
    .map(|(file, text)| (file.to_owned(), text.to_owned()))
    .into();
    for (file, text) in changes {
        sources.insert((*file).to_owned(), (*text).to_owned());
    }
    breaks(&Tree::of(&sources, &[LIB]))
}

const LIB_KEPT: &str = "mod shared;\nmod other { pub mod deep; }\n#[cfg(mobile)]\nmod mobile;\n#[cfg(desktop)]\npub mod pc;\n";

#[test]
fn a_planted_path_into_a_side_is_found() {
    assert_eq!(planted(&[]), Vec::<String>::new());
    for (file, text) in [
        ("shared.rs", "use crate::pc::tray;"),
        ("shared.rs", "use crate::pc;"),
        ("shared.rs", "use crate::pc::*;"),
        ("shared.rs", "use crate::r#pc::tray;"),
        ("shared.rs", "fn f() { self::super::pc::run() }"),
        ("shared.rs", "use crate::mobile::run;"),
        ("shared.rs", "use crate::{other, pc::{tray::go, run}};"),
        (
            "shared.rs",
            "use crate::{self as root}; fn f() { root::pc::run() }",
        ),
        ("shared.rs", "use crate as root; fn f() { root::pc::run() }"),
        (
            "shared.rs",
            "extern crate self as shell; fn f() { shell::pc::run() }",
        ),
        ("shared.rs", "fn f() { super::pc::run() }"),
        ("shared.rs", "use super as up; fn f() { up::pc::run() }"),
        ("shared.rs", "use super::*; fn f() { pc::run() }"),
        (
            "shared.rs",
            "fn f() { let _: Option<crate::pc::tray::Go> = None; }",
        ),
        ("shared.rs", "impl crate::pc::Go for X {}"),
        ("shared.rs", "#[derive(crate::pc::Go)] struct X;"),
        ("shared.rs", "pub(in crate::pc) fn f() {}"),
        (
            "shared.rs",
            "fn f() { println!(\"{}\", crate::pc::tray::go()) }",
        ),
        (
            "shared.rs",
            "macro_rules! m { () => { $crate::pc::run() } }",
        ),
        (
            "shared.rs",
            "macro_rules! m { () => { use crate::{other, pc::{tray}}; } }",
        ),
        ("shared.rs", "fn f() { vec![vec![crate::pc::run()]]; }"),
        ("shared.rs", "#[cfg(not(test))] fn f() { crate::pc::run() }"),
        (
            "shared.rs",
            "#[cfg(any(test, windows))] fn f() { crate::pc::run() }",
        ),
        ("other/deep.rs", "fn f() { super::super::pc::run() }"),
        (
            "other/deep.rs",
            "mod inner { fn f() { super::super::super::pc::run() } }",
        ),
        ("other/deep.rs", "#[path = \"../pc/tray.rs\"] mod mine;"),
    ] {
        let found = planted(&[(file, text)]);
        assert!(
            found.iter().any(|f| f.starts_with(&format!("{file}:1: "))),
            "{text}: {found:?}"
        );
    }
    // A rename made in one module and used from another.
    let found = planted(&[
        ("shared.rs", "pub use crate as root;"),
        (
            "other/deep.rs",
            "\nfn f() { crate::shared::root::pc::run() }",
        ),
    ]);
    assert_eq!(
        found,
        ["other/deep.rs:2: names `crate::shared::root::pc::run`"]
    );
    // A path into a side that only leads on to shared code by a re-export there.
    let found = planted(&[
        (
            "pc/mod.rs",
            "pub mod tray;\npub use crate::other::deep;\npub fn run() {}\n",
        ),
        ("shared.rs", "use crate::pc::deep;"),
    ]);
    assert_eq!(found, ["shared.rs:1: names `crate::pc::deep`"]);
}

#[test]
fn a_planted_side_name_in_a_cfg_is_found_in_every_form() {
    for text in [
        "#[cfg(desktop)] fn f() {}",
        "#[cfg(not(mobile))] fn f() {}",
        "#[cfg(all(windows, any(desktop, test)))] fn f() {}",
        "#[cfg_attr(mobile, allow(dead_code))] fn f() {}",
        "#[cfg_attr(windows, cfg(desktop))] fn f() {}",
        "#![cfg(desktop)]",
        "struct S { #[cfg(desktop)] a: u8 }",
        "enum E { #[cfg(desktop)] A }",
        "fn f() { match 1 { #[cfg(desktop)] _ => {} } }",
        "fn f() { #[cfg(desktop)] { } }",
        "fn f() -> bool { cfg!(desktop) }",
        "fn f() { if cfg!(all(windows, mobile)) {} }",
        "fn f() { assert!(cfg!(mobile)); }",
        "macro_rules! m { () => { #[cfg(mobile)] fn f() {} } }",
        "cfg_if! { if #[cfg(desktop)] { fn f() {} } }",
        "cfg_select! { desktop => { fn f() {} } _ => {} }",
        "cfg_select! { windows => {} any(unix, mobile) => {} }",
        // Test code too: a test build is a PC build, so the split has no place there.
        "#[cfg(test)] mod tests { #[cfg(desktop)] fn f() {} }",
    ] {
        for file in ["shared.rs", "pc/tray.rs"] {
            let found = planted(&[(file, text)]);
            assert!(
                found
                    .iter()
                    .any(|f| f.starts_with(&format!("{file}:1: ")) && f.ends_with("in a cfg")),
                "{file}: {text}: {found:?}"
            );
        }
    }
}

#[test]
fn what_the_rules_allow_is_not_reported() {
    for (file, text) in [
        ("shared.rs", "// crate::pc::run and #[cfg(desktop)]\nfn f() {}"),
        ("shared.rs", "/// [`crate::pc::run`]\nfn f() { let _ = \"crate::pc::run #[cfg(mobile)]\"; }"),
        ("shared.rs", "struct pcx; fn f(pc: u8, mobile: u8) { let desktop = pc + mobile; g(desktop) }"),
        ("shared.rs", "fn f() { crate::other::pc_like(); info.pc.run(); other_crate::pc::run() }"),
        ("shared.rs", "mod pc { pub fn run() {} } fn f() { pc::run(); self::pc::run() }"),
        ("shared.rs", "fn cfg(desktop: bool) -> bool { desktop } fn f(mobile: bool) { cfg(mobile); }"),
        ("shared.rs", "#[cfg_attr(test, doc(mobile))] fn f() {}"),
        ("shared.rs", "#[cfg(target_os = \"desktop\")] fn f() {}"),
        ("shared.rs", "#[cfg(test)] use crate::pc::tray;"),
        ("shared.rs", "#[cfg(test)] mod tests { use crate::pc::tray; fn f() { println!(\"{}\", crate::pc::run()) } }"),
        ("shared.rs", "#[cfg(all(test, windows))] fn f() { crate::pc::run() }"),
        ("shared.rs", "#[test] fn f() { crate::pc::run() }"),
        ("shared.rs", "struct S { #[cfg(test)] a: crate::pc::tray::Go }"),
        ("shared.rs", "fn f() { #[cfg(test)] let _ = crate::pc::run(); #[cfg(test)] { crate::pc::run() } }"),
        ("pc/tray.rs", "use crate::mobile_like; use super::run; use crate::pc::tray;"),
    ] {
        assert_eq!(planted(&[(file, text)]), Vec::<String>::new(), "{text}");
    }
    // A file reached only through a test module is test code.
    assert_eq!(
        planted(&[
            ("shared.rs", "#[cfg(test)] mod tests;"),
            ("shared/tests.rs", "mod helpers;"),
            ("shared/tests/helpers.rs", "use crate::pc::tray;"),
        ]),
        Vec::<String>::new()
    );
}

#[test]
fn lib_rs_may_name_the_sides_only_on_their_mod_lines_and_in_run() {
    for (added, what) in [
        ("pub use pc::tray;", "names"),
        ("use crate::pc::tray;", "names"),
        ("pub use crate::mobile::*;", "names"),
        ("pub type Tray = pc::tray::Go;", "names"),
        ("fn helper() { pc::run() }", "names"),
        ("#[cfg(desktop)]\nfn helper() {}", "in a cfg"),
    ] {
        let found = planted(&[(LIB, &format!("{LIB_KEPT}{added}\n"))]);
        assert!(
            found
                .iter()
                .any(|f| f.starts_with("lib.rs:") && f.contains(what)),
            "{added}: {found:?}"
        );
    }
    // A mod line under another `cfg` than its own side's.
    for wrong in [
        "#[cfg(mobile)]\npub mod pc;",
        "#[cfg(any(desktop, test))]\npub mod pc;",
    ] {
        let found = planted(&[(
            LIB,
            &LIB_KEPT.replace("#[cfg(desktop)]\npub mod pc;", wrong),
        )]);
        assert!(
            found.iter().any(|f| f.ends_with("in a cfg")),
            "{wrong}: {found:?}"
        );
    }
}

#[test]
fn a_file_that_no_mod_line_reaches_is_reported() {
    assert_eq!(
        planted(&[("shared/stray.rs", "use crate::pc::tray;")]),
        ["shared/stray.rs: no `mod` line leads to this file, so nothing checks it"]
    );
}
