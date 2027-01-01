//! CommonJS, by static scan.
//!
//! The engine runs modules only, and a host function cannot load a module while code is running, so a
//! `require()` that waits for its file is not on offer. What can be done is to read the file first:
//! the `tsrs` parser finds every `require("literal")`, and the file is rewritten into a module that
//! imports those targets up front and defines `require`, `module`, `exports`, `__filename` and
//! `__dirname` around the original body.
//!
//! What that means for callers, and what it costs:
//!
//! - `require("x")` needs a string literal. A computed specifier throws MODULE_NOT_FOUND saying so.
//! - Every static require runs before the file does, even one inside an `if` or a function.
//! - Targets that are CommonJS give `module.exports`; ESM files and the modules this runtime ships give
//!   their namespace (a shipped module gives its default export when it has one).
//! - A cycle executes top-down like Node: an unfinished CommonJS ancestor defers to the cycle root so
//!   exports assigned before `require()` are visible to the required module.
//! - The body is module code, so it is strict: `with`, octal literals and `arguments.callee` do not parse.
//! - Every require goes through `require.cache`, the module table in `runtime/js/module.js`: a hit is
//!   served from it, and a file deleted from it runs its body again, with a fresh `module`. The body is
//!   kept as a function of its module for that.
//!
//! A file is wrapped when it has no `import` or `export` and uses `require`, `module`, `exports`,
//! `__filename` or `__dirname` without declaring it, or is called `.cjs`. A module that calls a free
//! `require` gets just that function (as in LLRT), with no shell and no `module` or `exports`.

use std::cell::RefCell;
use std::collections::HashMap;

use tsrs_ast::{Kind as K, ModifierFlags, Node, SourceFile, SourceFileParseOptions};
use tsrs_core::{P, ScriptKind};

const NAMES: [&str; 5] = ["require", "module", "exports", "__filename", "__dirname"];

fn is_export_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with("__") && name != "default"
}

fn unwrap_parens(mut n: P<Node>) -> P<Node> {
    while n.kind() == K::ParenthesizedExpression {
        n = n.as_parenthesized_expression().expression();
    }
    n
}

fn is_specific_id(n: P<Node>, name: &str) -> bool {
    let n = unwrap_parens(n);
    n.kind() == K::Identifier && n.text() == name
}

fn is_specific_member(n: P<Node>, obj: &str, prop: &str) -> bool {
    let n = unwrap_parens(n);
    if n.kind() != K::PropertyAccessExpression {
        return false;
    }
    let m = n.as_property_access_expression();
    is_specific_id(m.expression, obj) && m.name.text() == prop
}

fn string_value(n: P<Node>) -> Option<String> {
    let n = unwrap_parens(n);
    match n.kind() {
        K::StringLiteral | K::NoSubstitutionTemplateLiteral => Some(n.text().to_owned()),
        _ => None,
    }
}

fn static_prop_name(key: P<Node>) -> Option<String> {
    match key.kind() {
        K::Identifier | K::StringLiteral | K::NoSubstitutionTemplateLiteral | K::NumericLiteral => {
            Some(key.text().to_owned())
        }
        K::ComputedPropertyName => string_value(key.as_computed_property_name().expression),
        _ => None,
    }
}

fn node_start(source: &str, n: P<Node>) -> u32 {
    let end = n.end().source_offset().unwrap_or_default();
    let raw = n.pos().source_offset().unwrap_or(end);
    tsrs_scanner::skip_trivia(source, raw).min(end)
}

fn has_module_syntax(file: P<SourceFile>) -> bool {
    for &stmt in file.statements().nodes() {
        if matches!(
            stmt.kind(),
            K::ImportDeclaration | K::ExportDeclaration | K::ExportAssignment
        ) || tsrs_ast::has_modifier(stmt, ModifierFlags::Export)
        {
            return true;
        }
    }
    false
}

fn is_identifier_reference(n: P<Node>) -> bool {
    if n.kind() != K::Identifier {
        return false;
    }
    let Some(parent) = n.parent() else {
        return true;
    };
    match parent.kind() {
        K::ShorthandPropertyAssignment => parent.name() == Some(n),
        K::PropertyAccessExpression => parent.as_property_access_expression().name != n,
        K::PropertyAssignment => parent.as_property_assignment().name() != n,
        K::MethodDeclaration
        | K::GetAccessor
        | K::SetAccessor
        | K::PropertyDeclaration
        | K::VariableDeclaration
        | K::Parameter
        | K::BindingElement
        | K::FunctionDeclaration
        | K::FunctionExpression
        | K::ClassDeclaration
        | K::ClassExpression => parent.name() != Some(n),
        K::LabeledStatement | K::BreakStatement | K::ContinueStatement => false,
        K::ImportSpecifier
        | K::NamespaceImport
        | K::ImportClause
        | K::NamespaceExport
        | K::ImportAttribute => false,
        K::ExportSpecifier => {
            let spec = parent.as_export_specifier();
            let from_other = parent.parent().and_then(|p| p.parent()).is_some_and(|p| {
                p.kind() == K::ExportDeclaration
                    && p.as_export_declaration().module_specifier.is_some()
            });
            if from_other {
                return false;
            }
            match spec.property_name {
                Some(prop) => prop == n,
                None => spec.name == n,
            }
        }
        _ => true,
    }
}

fn is_user_declaration(d: P<Node>) -> bool {
    matches!(
        d.kind(),
        K::VariableDeclaration
            | K::Parameter
            | K::BindingElement
            | K::FunctionDeclaration
            | K::FunctionExpression
            | K::ClassDeclaration
            | K::ClassExpression
            | K::ImportClause
            | K::ImportSpecifier
            | K::NamespaceImport
    )
}

fn is_bound_in_enclosing_scope(n: P<Node>, name: &str) -> bool {
    let mut parent = n.parent();
    while let Some(p) = parent {
        if let Some(sym) = p.locals().and_then(|t| t.lookup(name))
            && sym.declarations().iter().any(|&d| is_user_declaration(d))
        {
            return true;
        }
        if p.kind() == K::FunctionExpression && p.name().is_some_and(|x| x.text() == name) {
            return true;
        }
        if p.kind() == K::ClassExpression && p.name().is_some_and(|x| x.text() == name) {
            return true;
        }
        parent = p.parent();
    }
    false
}

/// Which of the five names `file` uses without declaring them itself.
fn unresolved_names(file: P<SourceFile>) -> Vec<&'static str> {
    tsrs_binder::bind_source_file(file);
    let mut found = [false; 5];
    fn visit(n: P<Node>, found: &mut [bool; 5]) {
        if n.kind() == K::Identifier {
            let text = n.text();
            if let Some(idx) = NAMES.iter().position(|&name| name == text)
                && !found[idx]
                && is_identifier_reference(n)
                && !is_bound_in_enclosing_scope(n, text)
            {
                found[idx] = true;
            }
        }
        n.for_each_child(&mut |child| {
            visit(child, found);
            false
        });
    }
    visit(file.as_node(), &mut found);
    NAMES
        .into_iter()
        .enumerate()
        .filter_map(|(i, name)| found[i].then_some(name))
        .collect()
}

#[derive(Default)]
struct Scan {
    requires: Vec<String>,
    free_name: bool,
    exports: Vec<String>,
    reexports: Vec<String>,
    /// Names bound to the result of a `createRequire(...)` call: `const require = createRequire(..)`.
    created: Vec<String>,
    /// Every `name("literal")` call, by callee name.
    calls: Vec<(String, String)>,
    /// `const x = require("s")` (or `_interopRequireWildcard(require("s"))`): the local and the file.
    bound: Vec<(String, String)>,
    /// Locals whose names this file hands on (`module.exports = x`), settled against `bound`.
    handed: Vec<String>,
    /// Something is exported that the scan cannot name.
    opaque: bool,
}

/// `require("s")`, or one interop helper around it: `__toESM(require("s"))`,
/// `_interopRequireWildcard(require("s"))`.
fn required(expr: P<Node>) -> Option<String> {
    let expr = unwrap_parens(expr);
    if expr.kind() != K::CallExpression {
        return None;
    }
    let call = expr.as_call_expression();
    let args = call.arguments.nodes();
    if is_specific_id(call.expression, "require") {
        return match args {
            [only] if only.kind() == K::StringLiteral => Some(only.text().to_owned()),
            _ => None,
        };
    }
    if unwrap_parens(call.expression).kind() == K::Identifier
        && let Some(&arg0) = args.first()
        && arg0.kind() != K::SpreadElement
    {
        let inner = unwrap_parens(arg0);
        if inner.kind() == K::CallExpression
            && is_specific_id(inner.as_call_expression().expression, "require")
        {
            return required(inner);
        }
    }
    None
}

/// The callee name a require made and called in one expression is filed under: not an identifier.
const INLINE_CREATED: &str = "(createRequire)";

/// Whether `expr` makes a require with `createRequire`: `createRequire(..)`, `module.createRequire(..)`,
/// or that call inside an arrow or function called on the spot.
fn creates_require(expr: P<Node>) -> bool {
    let expr = unwrap_parens(expr);
    if expr.kind() != K::CallExpression {
        return false;
    }
    let call = expr.as_call_expression();
    let callee = unwrap_parens(call.expression);
    match callee.kind() {
        K::Identifier => callee.text() == "createRequire",
        K::PropertyAccessExpression => {
            callee.as_property_access_expression().name.text() == "createRequire"
        }
        K::ArrowFunction if call.arguments.nodes().is_empty() => {
            let Some(body) = callee.body() else {
                return false;
            };
            if body.kind() == K::Block {
                match body.as_block().statements.nodes() {
                    [only] if only.kind() == K::ReturnStatement => only
                        .as_return_statement()
                        .expression()
                        .is_some_and(creates_require),
                    _ => false,
                }
            } else {
                creates_require(body)
            }
        }
        K::FunctionExpression if call.arguments.nodes().is_empty() => {
            let Some(body) = callee.body() else {
                return false;
            };
            if body.kind() == K::Block {
                match body.as_block().statements.nodes() {
                    [only] if only.kind() == K::ReturnStatement => only
                        .as_return_statement()
                        .expression()
                        .is_some_and(creates_require),
                    _ => false,
                }
            } else {
                false
            }
        }
        _ => false,
    }
}

/// `exports`, or `module.exports`.
fn is_exports(expr: P<Node>) -> bool {
    is_specific_id(expr, "exports") || is_specific_member(expr, "module", "exports")
}

/// Whether `node` mentions `exports` anywhere: the test for a Babel re-export loop.
fn mentions_exports(node: P<Node>) -> bool {
    let mut found = false;
    fn walk(n: P<Node>, found: &mut bool) {
        if *found {
            return;
        }
        if n.kind() == K::Identifier && n.text() == "exports" && is_identifier_reference(n) {
            *found = true;
            return;
        }
        n.for_each_child(&mut |child| {
            walk(child, found);
            *found
        });
    }
    walk(node, &mut found);
    found
}

impl Scan {
    fn export(&mut self, name: &str) {
        if is_export_name(name) && !self.exports.iter().any(|seen| seen == name) {
            self.exports.push(name.to_owned());
        }
    }

    fn reexport(&mut self, spec: String) {
        if !self.reexports.contains(&spec) {
            self.reexports.push(spec);
        }
    }

    fn keys(&mut self, object: P<Node>) {
        for &property in object.as_object_literal_expression().properties.nodes() {
            match property.kind() {
                K::PropertyAssignment => {
                    match static_prop_name(property.as_property_assignment().name()) {
                        Some(name) => self.export(&name),
                        None => self.opaque = true,
                    }
                }
                K::ShorthandPropertyAssignment => {
                    if let Some(name) = property.name() {
                        self.export(name.text());
                    } else {
                        self.opaque = true;
                    }
                }
                K::MethodDeclaration | K::GetAccessor | K::SetAccessor => {
                    match property.name().and_then(static_prop_name) {
                        Some(name) => self.export(&name),
                        None => self.opaque = true,
                    }
                }
                K::SpreadAssignment => self.source(property.as_spread_assignment().expression),
                _ => self.opaque = true,
            }
        }
    }

    /// `expr` is what `module.exports` becomes, or is merged into it: its names are this file's.
    fn source(&mut self, expr: P<Node>) {
        if let Some(spec) = required(expr) {
            self.reexport(spec);
            return;
        }
        let expr = unwrap_parens(expr);
        match expr.kind() {
            K::ConditionalExpression => {
                let cond = expr.as_conditional_expression();
                self.source(cond.when_true);
                self.source(cond.when_false);
            }
            K::BinaryExpression => {
                let bin = expr.as_binary_expression();
                match bin.operator_token.kind() {
                    K::AmpersandAmpersandToken | K::BarBarToken | K::QuestionQuestionToken => {
                        self.source(bin.left);
                        self.source(bin.right.get());
                    }
                    K::CommaToken => {
                        self.source(bin.right.get());
                    }
                    _ => self.opaque = true,
                }
            }
            K::ObjectLiteralExpression => self.keys(expr),
            K::Identifier => {
                let local = expr.text();
                if local != "exports" && !self.handed.iter().any(|seen| seen == local) {
                    self.handed.push(local.to_owned());
                }
            }
            K::CallExpression
                if is_specific_member(expr.as_call_expression().expression, "Object", "assign") =>
            {
                for &argument in expr.as_call_expression().arguments.nodes() {
                    if argument.kind() == K::SpreadElement {
                        self.opaque = true;
                    } else {
                        self.source(argument);
                    }
                }
            }
            K::CallExpression
                if is_specific_id(expr.as_call_expression().expression, "__toCommonJS") => {}
            K::FunctionExpression
            | K::ArrowFunction
            | K::ClassExpression
            | K::StringLiteral
            | K::NumericLiteral
            | K::TrueKeyword
            | K::FalseKeyword
            | K::NullKeyword
            | K::TemplateExpression
            | K::NoSubstitutionTemplateLiteral
            | K::ArrayLiteralExpression => {}
            _ => self.opaque = true,
        }
    }

    /// What was left to settle once the whole file is read: a handed-on local that is a required
    /// file is that file's names; any other local is something the scan cannot name.
    fn settle(&mut self) {
        for local in std::mem::take(&mut self.handed) {
            match self.bound.iter().find(|(name, _)| *name == local) {
                Some((_, spec)) => {
                    let spec = spec.clone();
                    self.reexport(spec);
                }
                None => self.opaque = true,
            }
        }
    }

    fn visit(&mut self, node: P<Node>) {
        match node.kind() {
            K::VariableDeclaration => {
                let decl = node.as_variable_declaration();
                if decl.name.kind() == K::Identifier
                    && let Some(init) = node.initializer()
                {
                    let name = decl.name.text();
                    if creates_require(init) && !self.created.iter().any(|n| n == name) {
                        self.created.push(name.to_owned());
                    }
                    if let Some(spec) = required(init) {
                        self.bound.push((name.to_owned(), spec));
                    }
                }
            }
            K::Identifier => {
                if NAMES.contains(&node.text()) && is_identifier_reference(node) {
                    self.free_name = true;
                }
            }
            K::CallExpression => {
                self.visit_call(node);
            }
            K::BinaryExpression => {
                let bin = node.as_binary_expression();
                if bin.operator_token.kind() == K::EqualsToken {
                    let left = unwrap_parens(bin.left);
                    let right = bin.right.get();
                    match left.kind() {
                        K::PropertyAccessExpression => {
                            let member = left.as_property_access_expression();
                            if is_exports(member.expression) {
                                self.export(member.name.text());
                            }
                            if is_specific_id(member.expression, "module")
                                && member.name.text() == "exports"
                            {
                                self.source(right);
                            }
                        }
                        K::ElementAccessExpression => {
                            let member = left.as_element_access_expression();
                            if is_exports(member.expression) {
                                match string_value(member.argument_expression) {
                                    Some(name) => self.export(&name),
                                    None => self.opaque = true,
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        node.for_each_child(&mut |child| {
            self.visit(child);
            false
        });
    }

    fn visit_call(&mut self, node: P<Node>) {
        let call = node.as_call_expression();
        let callee_raw = call.expression;
        let callee = unwrap_parens(callee_raw);
        let args = call.arguments.nodes();
        let arg_expr = |index: usize| {
            args.get(index)
                .copied()
                .filter(|a| a.kind() != K::SpreadElement)
        };

        let helper = match callee_raw.kind() {
            K::Identifier => Some(callee_raw.text()),
            K::PropertyAccessExpression => {
                Some(callee_raw.as_property_access_expression().name.text())
            }
            _ => None,
        };
        if matches!(helper, Some("__export" | "__exportStar"))
            && let Some(first) = arg_expr(0)
            && let Some(spec) = required(first)
        {
            self.reexport(spec);
        }
        if helper == Some("__export")
            && let Some(second) = arg_expr(1).map(unwrap_parens)
            && second.kind() == K::ObjectLiteralExpression
        {
            self.keys(second);
        }
        if helper == Some("__reExport")
            && let Some(second) = arg_expr(1)
        {
            self.source(second);
        }

        if is_specific_member(callee_raw, "Object", "defineProperty")
            && arg_expr(0).is_some_and(is_exports)
        {
            match arg_expr(1).and_then(string_value) {
                Some(name) => self.export(&name),
                None => self.opaque = true,
            }
        }
        if is_specific_member(callee_raw, "Object", "defineProperties")
            && arg_expr(0).is_some_and(is_exports)
        {
            match arg_expr(1).map(unwrap_parens) {
                Some(obj) if obj.kind() == K::ObjectLiteralExpression => self.keys(obj),
                _ => self.opaque = true,
            }
        }
        if is_specific_member(callee_raw, "Object", "assign") && arg_expr(0).is_some_and(is_exports)
        {
            for &argument in args.iter().skip(1) {
                if argument.kind() == K::SpreadElement {
                    self.opaque = true;
                } else {
                    self.source(argument);
                }
            }
        }

        // Babel's re-export: `Object.keys(_x).forEach(function (key) { .. exports[key] = _x[key] .. })`.
        if callee.kind() == K::PropertyAccessExpression {
            let member = callee.as_property_access_expression();
            if member.name.text() == "forEach" {
                let obj = unwrap_parens(member.expression);
                if obj.kind() == K::CallExpression {
                    let keys_call = obj.as_call_expression();
                    if is_specific_member(keys_call.expression, "Object", "keys")
                        && let Some(&source) = keys_call.arguments.nodes().first()
                        && source.kind() != K::SpreadElement
                        && let Some(callback) = arg_expr(0)
                        && mentions_exports(callback)
                    {
                        self.source(source);
                    }
                }
            }
        }

        // `(() => createRequire(import.meta.url))()("x")`
        if args.len() == 1
            && args[0].kind() == K::StringLiteral
            && callee.kind() == K::CallExpression
            && matches!(
                unwrap_parens(callee.as_call_expression().expression).kind(),
                K::ArrowFunction | K::FunctionExpression
            )
            && creates_require(callee)
        {
            let entry = (INLINE_CREATED.to_owned(), args[0].text().to_owned());
            if !self.calls.contains(&entry) {
                self.calls.push(entry);
            }
            if !self.created.iter().any(|name| name == INLINE_CREATED) {
                self.created.push(INLINE_CREATED.to_owned());
            }
        }

        if callee_raw.kind() == K::Identifier
            && args.len() == 1
            && args[0].kind() == K::StringLiteral
        {
            let spec = args[0].text().to_owned();
            let entry = (callee_raw.text().to_owned(), spec.clone());
            if !self.calls.contains(&entry) {
                self.calls.push(entry);
            }
            if callee_raw.text() == "require" && !self.requires.contains(&spec) {
                self.requires.push(spec);
            }
        }
    }
}

/// What a CommonJS file offers to an `import`: the names the scan found, its own and those of the
/// files it hands on, and whether there is more to it than that.
#[derive(Clone, Default)]
pub struct Shape {
    pub names: Vec<String>,
    pub opaque: bool,
}

/// A file's shape, with the modification time it was read at.
type Read = (Option<std::time::SystemTime>, Option<Shape>);

thread_local! {
    /// Shapes already read, by path.
    static SHAPES: RefCell<HashMap<String, Read>> =
        RefCell::new(HashMap::new());
}

/// The shape of the file at `path` when it is one [`wrap`] turns into a CommonJS shell; `None` for a
/// module, a script that is neither, or a file that cannot be read.
pub fn shape(path: &str) -> Option<Shape> {
    shape_of(path, &mut Vec::new())
}

fn shape_of(path: &str, seen: &mut Vec<String>) -> Option<Shape> {
    if !(path.ends_with(".js") || path.ends_with(".cjs")) {
        return None;
    }
    let modified = if crate::vfs::contains(path) {
        None
    } else {
        std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
    };
    if let Some(cached) = SHAPES.with(|shapes| {
        shapes
            .borrow()
            .get(path)
            .filter(|(at, _)| *at == modified)
            .map(|(_, shape)| shape.clone())
    }) {
        return cached;
    }
    if seen.iter().any(|visited| visited == path) || seen.len() > 16 {
        return Some(Shape::default());
    }
    seen.push(path.to_owned());
    let shape = crate::vfs::fs_read_to_string(path).ok().and_then(|code| {
        if !path.ends_with(".cjs") && !NAMES.iter().any(|name| code.contains(name)) {
            return None;
        }
        crate::compile::count_parse(path, "commonjs shape");
        let region = tsrs_core::arena::Region::new_scratch(65536);
        let _scope = region.enter();
        let file = tsrs_parser::parse_source_file(
            SourceFileParseOptions {
                file_name: "/input.js".into(),
                ..Default::default()
            },
            &code,
            ScriptKind::JS,
        );
        if file.diagnostics().iter().any(|d| d.code() != 1108) || has_module_syntax(file) {
            return None;
        }
        if !path.ends_with(".cjs") && unresolved_names(file).is_empty() {
            return None;
        }
        let mut scan = Scan::default();
        scan.visit(file.as_node());
        scan.settle();
        Some(followed(path, scan, seen))
    });
    seen.pop();
    SHAPES.with(|shapes| {
        shapes
            .borrow_mut()
            .insert(path.to_owned(), (modified, shape.clone()))
    });
    shape
}

/// The names of a scanned file, with those of the files it hands on added: a file handed on that is
/// not CommonJS, or not found, leaves the file opaque.
fn followed(path: &str, scan: Scan, seen: &mut Vec<String>) -> Shape {
    let mut shape = Shape {
        names: scan.exports,
        opaque: scan.opaque,
    };
    for spec in &scan.reexports {
        let target = crate::resolve::resolve_require(path, spec).ok();
        match target.and_then(|target| shape_of(&target, seen)) {
            Some(inner) => {
                shape.opaque |= inner.opaque;
                for name in inner.names {
                    if !shape.names.contains(&name) {
                        shape.names.push(name);
                    }
                }
            }
            None => shape.opaque = true,
        }
    }
    shape
}

/// Whether an import of `spec` from the file at `path` has to become a read off `module.exports`
/// (see [`interop`]): it names a CommonJS file whose names the scan cannot all read.
fn opaque(path: &str, spec: &str, keep: &dyn Fn(&str) -> bool) -> bool {
    if keep(spec) || crate::resolve::is_remote(spec) || spec.starts_with("node:") {
        return false;
    }
    crate::resolve::resolve(path, spec)
        .ok()
        .and_then(|target| shape(&target))
        .is_some_and(|shape| shape.opaque)
}

/// Every specifier the text writes after a `from`, without parsing it.
fn imported_from(code: &str) -> Option<Vec<&str>> {
    let bytes = code.as_bytes();
    let ident =
        |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80;
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = code[from..].find("from") {
        let start = from + offset;
        from = start + 4;
        if start > 0 && (ident(bytes[start - 1]) || bytes[start - 1] == b'.') {
            continue;
        }
        if bytes.get(from).is_some_and(|byte| ident(*byte)) {
            continue;
        }
        let mut at = from;
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        match bytes.get(at) {
            Some(quote @ (b'"' | b'\'')) => {
                let rest = &code[at + 1..];
                let end = rest.find([*quote as char, '\\', '\n'])?;
                if rest.as_bytes()[end] != *quote {
                    return None;
                }
                found.push(&rest[..end]);
            }
            Some(b'/') => return None,
            _ => {}
        }
    }
    Some(found)
}

fn module_export_name_text(node: P<Node>) -> String {
    node.text().to_owned()
}

/// An ES module's imports of CommonJS files the scan cannot read to the end, turned into reads off
/// `module.exports` after it has run.
fn interop(
    path: &str,
    code: &str,
    file: P<SourceFile>,
    keep: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let mut edits: Vec<(u32, u32, String)> = Vec::new();
    let mut prelude = String::new();
    let mut count = 0;
    let opaque = |spec: &str| opaque(path, spec, keep);
    for &statement in file.statements().nodes() {
        match statement.kind() {
            K::ImportDeclaration => {
                let import = statement.as_import_declaration();
                let Some(clause_node) = import.import_clause else {
                    continue;
                };
                let clause = clause_node.as_import_clause();
                if matches!(
                    clause.phase_modifier(),
                    K::TypeKeyword | K::DeferKeyword | K::SourceKeyword
                ) {
                    continue;
                }
                let Some(bindings) = clause.named_bindings else {
                    continue;
                };
                let spec_text = import.module_specifier.text();
                if !opaque(spec_text) {
                    continue;
                }
                let local = format!("__xcjs{count}");
                count += 1;
                if let Some(default_name) = clause.name {
                    prelude.push_str(&format!("const {}={local};", default_name.text()));
                }
                if bindings.kind() == K::NamespaceImport {
                    let ns = bindings.as_namespace_import().name();
                    prelude.push_str(&format!(
                        "const {}=Object.freeze(Object.assign(Object.create(null,{{[Symbol.toStringTag]:{{value:'Module'}}}}),{local},{{default:{local}}}));",
                        ns.text()
                    ));
                } else if bindings.kind() == K::NamedImports {
                    for &item in bindings.as_named_imports().elements.nodes() {
                        let spec = item.as_import_specifier();
                        if spec.is_type_only {
                            continue;
                        }
                        let imported = module_export_name_text(
                            spec.property_name().unwrap_or_else(|| spec.name()),
                        );
                        let read = if imported == "default" {
                            local.clone()
                        } else {
                            format!("{local}[{}]", quote(&imported))
                        };
                        prelude.push_str(&format!("const {}={read};", spec.name().text()));
                    }
                }
                let start = node_start(code, statement);
                let end = statement.end().source_offset().unwrap_or(start);
                edits.push((
                    start,
                    end,
                    format!("import {local} from {};", quote(spec_text)),
                ));
            }
            K::ExportDeclaration => {
                let export = statement.as_export_declaration();
                let Some(source) = export.module_specifier else {
                    continue;
                };
                if export.is_type_only {
                    continue;
                }
                let Some(clause) = export.export_clause.filter(|c| c.kind() == K::NamedExports)
                else {
                    continue;
                };
                let elements = clause.as_named_exports().elements.nodes();
                let source_text = source.text();
                if elements.is_empty() || !opaque(source_text) {
                    continue;
                }
                let local = format!("__xcjs{count}");
                count += 1;
                let mut names = Vec::new();
                for (index, &item) in elements.iter().enumerate() {
                    let specifier = item.as_export_specifier();
                    if specifier.is_type_only {
                        continue;
                    }
                    let imported =
                        module_export_name_text(specifier.property_name.unwrap_or(specifier.name));
                    let read = if imported == "default" {
                        local.clone()
                    } else {
                        format!("{local}[{}]", quote(&imported))
                    };
                    prelude.push_str(&format!("const {local}_{index}={read};"));
                    let exported = if specifier.name.kind() == K::StringLiteral {
                        quote(specifier.name.text())
                    } else {
                        export_name(specifier.name.text())
                    };
                    names.push(format!("{local}_{index} as {exported}"));
                }
                let start = node_start(code, statement);
                let end = statement.end().source_offset().unwrap_or(start);
                edits.push((
                    start,
                    end,
                    format!(
                        "import {local} from {};export {{{}}};",
                        quote(source_text),
                        names.join(",")
                    ),
                ));
            }
            _ => {}
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() + prelude.len() + 64);
    let start = if code.starts_with("#!") {
        code.find('\n').map_or(code.len(), |end| end + 1)
    } else {
        0
    };
    out.push_str(&code[..start]);
    out.push_str(&prelude);
    out.push('\n');
    let mut at = start;
    for (from, to, text) in edits {
        out.push_str(&code[at..from as usize]);
        out.push_str(&text);
        at = to as usize;
    }
    out.push_str(&code[at..]);
    Some(out)
}

/// The imports behind a `require` that `createRequire` made, and the statement that hands them to it.
fn created_requires(path: &str, scan: &Scan, keep: &dyn Fn(&str) -> bool) -> String {
    let mut imports = String::new();
    let mut entries = Vec::new();
    for (callee, spec) in &scan.calls {
        if !scan.created.contains(callee) {
            continue;
        }
        let key = if keep(spec) {
            spec.clone()
        } else {
            match crate::resolve::resolve_require(path, spec) {
                Ok(target) => target,
                Err(_) => continue,
            }
        };
        if entries
            .iter()
            .any(|(seen, _): &(String, usize)| seen == &key)
        {
            continue;
        }
        let index = entries.len();
        imports.push_str(&format!("import * as __xc{index} from {};", quote(&key)));
        entries.push((key, index));
    }
    if entries.is_empty() {
        return String::new();
    }
    imports.push_str("(globalThis[Symbol.for('xmas.cjs.ns')]??=new Map())");
    for (key, index) in &entries {
        imports.push_str(&format!(".set({},__xc{index})", quote(key)));
    }
    imports.push_str(";\n");
    imports
}

/// A name as it can stand after `as` in an export clause: itself when it is an identifier, a string
/// otherwise (`Object.defineProperty(exports, "a-b", ..)`).
fn export_name(name: &str) -> String {
    let mut chars = name.chars();
    let identifier = chars
        .next()
        .is_some_and(|c| c == '_' || c == '$' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c == '$' || c.is_alphanumeric());
    if identifier {
        name.to_owned()
    } else {
        quote(name)
    }
}

fn is_local_or_unprovided_scheme(spec: &str) -> bool {
    if spec == "."
        || spec == ".."
        || spec.starts_with("./")
        || spec.starts_with("../")
        || spec.starts_with(".\\")
        || spec.starts_with("..\\")
    {
        return true;
    }
    let bytes = spec.as_bytes();
    if matches!(bytes.first(), Some(b'/' | b'\\'))
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
        || spec.starts_with("file:")
    {
        return true;
    }
    if let Some((scheme, _)) = spec.split_once(':') {
        let mut chars = scheme.bytes();
        let valid_scheme = chars.next().is_some_and(|b| b.is_ascii_alphabetic())
            && chars.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if valid_scheme
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
            && !scheme.eq_ignore_ascii_case("data")
        {
            return true;
        }
    }
    false
}

fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

/// The shell around `code` when it is a CommonJS file, or just a `require` when it is a module that
/// calls one; nothing when it needs neither.
pub fn wrap(
    path: &str,
    code: &str,
    keep: &dyn Fn(&str) -> bool,
    optional: &dyn Fn(&str) -> bool,
    main: bool,
) -> Option<String> {
    let cjs_name = path.ends_with(".cjs");
    if !cjs_name && !NAMES.iter().any(|name| code.contains(name)) && !code.contains("createRequire")
    {
        if !code.contains("import") && !code.contains("export") {
            return None;
        }
        if imported_from(code)
            .is_some_and(|specs| !specs.iter().any(|spec| opaque(path, spec, keep)))
        {
            return None;
        }
    }
    crate::compile::count_parse(path, "commonjs");
    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: "/input.js".into(),
            ..Default::default()
        },
        code,
        ScriptKind::JS,
    );
    if file.diagnostics().iter().any(|d| d.code() != 1108) {
        return None;
    }
    let is_module = has_module_syntax(file);
    let rewritten = if is_module {
        interop(path, code, file, keep)
    } else {
        None
    };
    let code = rewritten.as_deref().unwrap_or(code);
    let unresolved = unresolved_names(file);
    let wants_require = unresolved.contains(&"require");
    let is_cjs = !is_module && (cjs_name || !unresolved.is_empty());
    let mut scan = Scan::default();
    scan.visit(file.as_node());
    let created = created_requires(path, &scan, keep);
    if !is_cjs && !(is_module && wants_require) {
        if created.is_empty() {
            return rewritten;
        }
        return Some(format!("{created}{code}"));
    }
    scan.settle();
    let names = followed(
        path,
        Scan {
            exports: scan.exports.clone(),
            reexports: scan.reexports.clone(),
            ..Scan::default()
        },
        &mut vec![path.to_owned()],
    )
    .names;

    let mut shell = created;
    let mut table = Vec::new();
    let mut absent = Vec::new();
    let mut index = 0;
    for spec in scan.requires.iter() {
        let mut is_cjs_dep = false;
        let key = if keep(spec) {
            spec.clone()
        } else {
            match crate::resolve::resolve_require(path, spec) {
                Ok(target) => {
                    is_cjs_dep = shape(&target).is_some();
                    target
                }
                Err(reason)
                    if optional(spec)
                        || spec.starts_with('#')
                        || spec.starts_with("node:")
                        || is_local_or_unprovided_scheme(spec) =>
                {
                    if !absent
                        .iter()
                        .any(|entry: &(String, String)| &entry.0 == spec)
                    {
                        absent.push((spec.clone(), reason));
                    }
                    continue;
                }
                Err(_) => spec.clone(),
            }
        };
        shell.push_str(&format!("import * as __d{index} from {};", quote(&key)));
        table.push(format!(
            "[{},[__d{index},{},{is_cjs_dep}]]",
            quote(spec),
            quote(&key)
        ));
        index += 1;
    }
    let quoted = quote(path);
    shell.push_str(
        "const __rt=globalThis[Symbol.for('xmas.cjs.rt')];const __r=(globalThis[Symbol.for('xmas.cjs')]??=new Map());",
    );
    if is_cjs {
        let directory = path
            .rsplit_once('/')
            .map_or(".", |(directory, _)| directory);
        shell.push_str(&format!(
            "const module=__rt.record({quoted});module.cjs=true;{}\
             const exports=module.exports;const __filename={quoted};const __dirname={};",
            if main { "__rt.setMain(module);" } else { "" },
            quote(directory),
        ));
    }
    shell.push_str(&format!("const __deps=new Map([{}]);", table.join(",")));
    let absent: Vec<String> = absent
        .iter()
        .map(|(spec, reason)| format!("[{},{}]", quote(spec), quote(reason)))
        .collect();
    shell.push_str(&format!("const __absent=new Map([{}]);", absent.join(",")));
    shell.push_str(&format!(
        "const __mkreq=__m=>{{const require=s=>{{const d=__deps.get(s);\
         if(!d){{const why=__absent.get(s);\
         if(why===undefined&&typeof s==='string'){{const hit=__rt.dynamic(__m,{quoted},s,true);if(hit!==__rt.miss)return hit;}}\
         const code=typeof s==='string'&&s.startsWith('node:')?'ERR_UNKNOWN_BUILTIN_MODULE':'MODULE_NOT_FOUND';\
         throw Object.assign(new Error(why??`Cannot find module '${{s}}': require is resolved by static scan, so the specifier must be a string literal`),{{code}});}}\
         const[ns,k]=d;\
         if(k[0]!=='/'&&k[1]!==':'){{const c=__rt.builtin(s);return c!==__rt.miss?c:(ns.default??ns)}}\
         return __rt.load(k,__m,ns,s)}};\
         require.resolve=s=>{{const k=String(s);\
         if(globalThis.__module_module&&globalThis.__module_module.isBuiltin(k))return globalThis.__module_module.builtinModules.includes(k)?k:k.replace(/^node:/,'');\
         try{{return __xmas_require_resolve({quoted},k);}}catch(e){{throw Object.assign(new Error(e&&e.message?e.message:`Cannot resolve '${{k}}'`),{{code:'MODULE_NOT_FOUND'}});}}}};
         require.cache=__rt.cache;\
         Object.defineProperty(require,'main',{{get:__rt.main,enumerable:true,configurable:true}});\
         __rt.own(__m,require);return require}};\
         const require=__mkreq({});",
        if is_cjs { "module" } else { "undefined" },
    ));
    if !is_cjs {
        shell.push_str(code);
        return Some(shell);
    }
    shell.push_str("let __xdef;\nexport {__xdef as default};\n");
    for (index, name) in names.iter().enumerate() {
        if name == "default" {
            continue;
        }
        shell.push_str(&format!(
            "let __xe{index};\nexport {{__xe{index} as {}}};\n",
            export_name(name)
        ));
    }
    shell.push_str("module.__sync=()=>{const __xexp=module.exports;__xdef=__xexp;");
    for (index, name) in names.iter().enumerate() {
        if name == "default" {
            continue;
        }
        shell.push_str(&format!(
            "__xe{index}=__xexp!=null?__xexp[{}]:undefined;",
            quote(name)
        ));
    }
    shell.push_str("};\n");
    shell.push_str("const __body=function(exports,require,module,__filename,__dirname){");
    shell.push_str(code);
    shell.push_str(&format!(
        "\n}};\
         __rt.define({quoted},__m=>{{__body.call(__m.exports,__m.exports,__mkreq(__m),__m,__filename,__dirname)}});\
         module.__exec=()=>{{if(module.__started)return module.exports;module.__started=true;let __xok=false;\
         try{{__body.call(module.exports,exports,require,module,__filename,__dirname);module.loaded=true;__xok=true;\
         }}finally{{if(!__xok)__rt.drop(module);module.__sync();}}return module.exports;}};\n",
    ));
    shell.push_str(
        "{const __xwait=new Set();\
         for(const[__xns,__xk,__xc]of __deps.values()){\
           if(!__xc||__xk===module.id)continue;\
           try{void __xns.default;}catch(e){if(e instanceof ReferenceError)__xwait.add(__xk);}\
           const __xdm=__r.get(__xk);\
           if(__xdm&&__xdm.__wait){for(const __xw of __xdm.__wait)if(__xw!==module.id)__xwait.add(__xw);}\
         }\
         if(__xwait.size>0){module.__wait=__xwait;module.__sync();}\
         else{\
           module.__exec();\
           const __xq=[module.id];\
           while(__xq.length>0){\
             const __xk=__xq.shift();\
             for(const[__xmk,__xmv]of __r){\
               if(__xmv.__wait&&__xmv.__wait.delete(__xk)&&__xmv.__wait.size===0){\
                 __xmv.__wait=null;\
                 if(!__xmv.__started&&__xmv.__exec)__xmv.__exec();\
                 __xq.push(__xmk);\
               }\
             }\
           }\
         }}\n",
    );
    Some(shell)
}

#[cfg(test)]
mod tests {
    use super::is_local_or_unprovided_scheme;

    #[test]
    fn classifies_local_paths_and_non_remote_schemes() {
        for spec in [
            ".",
            "..",
            "./absent.cjs",
            "../absent.cjs",
            ".\\absent.cjs",
            "..\\absent.cjs",
            "/abs/absent.cjs",
            "\\abs\\absent.cjs",
            "C:/abs/absent.cjs",
            "Z:\\abs\\absent.cjs",
            "file:///abs/absent.cjs",
            "bun:sqlite",
            "deno:std",
            "cloudflare:workers",
            "xmas:nonexistent",
            "custom+proto:foo",
        ] {
            assert!(
                is_local_or_unprovided_scheme(spec),
                "expected true for {spec}"
            );
        }
        for spec in [
            "lodash",
            "@scope/pkg",
            "@scope/pkg/subpath",
            "http://example.com/a.js",
            "https://example.com/a.js",
            "HTTPS://example.com/a.js",
            "data:text/javascript,export default 1",
            "DATA:text/javascript,export default 1",
            "",
        ] {
            assert!(
                !is_local_or_unprovided_scheme(spec),
                "expected false for {spec}"
            );
        }
    }
}
