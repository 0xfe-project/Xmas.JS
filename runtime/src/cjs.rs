//! CommonJS, by static scan.
//!
//! The engine runs modules only, and a host function cannot load a module while code is running, so a
//! `require()` that waits for its file is not on offer. What can be done is to read the file first: oxc
//! finds every `require("literal")`, and the file is rewritten into a module that imports those targets
//! up front and defines `require`, `module`, `exports`, `__filename` and `__dirname` around the
//! original body.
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

use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Argument, AssignmentExpression, AssignmentTarget, BindingPatternKind, CallExpression, Expression,
    IdentifierReference, ImportDeclarationSpecifier, ImportOrExportKind, ModuleExportName,
    ObjectExpression, ObjectPropertyKind, Program, Statement, VariableDeclarator,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;

const NAMES: [&str; 5] = ["require", "module", "exports", "__filename", "__dirname"];

/// Names a CommonJS file can be imported by, beyond `default`.
///
/// Read off the source, the way node's cjs-module-lexer reads it: `exports.name = ...`,
/// `module.exports.name = ...`, `exports['name'] = ...`, `Object.defineProperty(exports, 'name', ..)`,
/// the keys of an object literal assigned to `module.exports` or handed to `Object.assign(exports,
/// ..)`, and -- followed into the other file -- `module.exports = require('x')`, in every branch of an
/// `if`, a `?:` or a `||`, so react's `NODE_ENV` switch between two builds offers the names of both.
///
/// That is a scan, not an analysis, and some files cannot be read this way: `module.exports =
/// build()`, `exports[name] = ...`. Such a file is *opaque*, and an `import { x }` of it is turned
/// into a read of `x` off `module.exports` after the file has run (see `interop`), rather than a
/// link error for a name that will be there.
fn is_export_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with("__") && name != "default"
}

#[derive(Default)]
struct Scan {
    requires: Vec<String>,
    free_name: bool,
    exports: Vec<String>,
    reexports: Vec<String>,
    /// Names bound to the result of a `createRequire(...)` call: `const require = createRequire(..)`.
    created: Vec<String>,
    /// Every `name("literal")` call, by callee name. The ones whose callee is in `created` are the
    /// files a createRequire'd require may ask for.
    calls: Vec<(String, String)>,
    /// `const x = require("s")` (or `_interopRequireWildcard(require("s"))`): the local and the file.
    bound: Vec<(String, String)>,
    /// Locals whose names this file hands on (`module.exports = x`), settled against `bound` once the
    /// whole file has been read.
    handed: Vec<String>,
    /// Something is exported that the scan cannot name.
    opaque: bool,
}

/// `require("s")`, or one interop helper around it: `__toESM(require("s"))`,
/// `_interopRequireWildcard(require("s"))`.
fn required(expr: &Expression) -> Option<String> {
    let Expression::CallExpression(call) = expr.get_inner_expression() else {
        return None;
    };
    if call.callee.is_specific_id("require") {
        return match call.arguments.first() {
            Some(Argument::StringLiteral(text)) if call.arguments.len() == 1 => Some(text.value.to_string()),
            _ => None,
        };
    }
    if matches!(call.callee.get_inner_expression(), Expression::Identifier(_))
        && let Some(argument) = call.arguments.first()
        && let Some(inner) = argument.as_expression()
        && let Expression::CallExpression(inner_call) = inner.get_inner_expression()
        && inner_call.callee.is_specific_id("require")
    {
        return required(inner);
    }
    None
}

/// The callee name a require made and called in one expression is filed under: not an identifier.
const INLINE_CREATED: &str = "(createRequire)";

/// Whether `expr` makes a require with `createRequire`: `createRequire(..)`, `module.createRequire(..)`,
/// or that call inside an arrow or function called on the spot, which is how rolldown writes it in an
/// ESM bundle that requires an external package:
/// `var __require = /* #__PURE__ */ (() => createRequire(import.meta.url))();`.
fn creates_require(expr: &Expression) -> bool {
    let Expression::CallExpression(call) = expr.get_inner_expression() else {
        return false;
    };
    match call.callee.get_inner_expression() {
        Expression::Identifier(callee) => callee.name == "createRequire",
        Expression::StaticMemberExpression(member) => member.property.name == "createRequire",
        Expression::ArrowFunctionExpression(arrow) if call.arguments.is_empty() => {
            match arrow.body.statements.as_slice() {
                [Statement::ExpressionStatement(only)] if arrow.expression => creates_require(&only.expression),
                [Statement::ReturnStatement(only)] => only.argument.as_ref().is_some_and(creates_require),
                _ => false,
            }
        }
        Expression::FunctionExpression(function) if call.arguments.is_empty() => {
            match function.body.as_ref().map(|body| body.statements.as_slice()) {
                Some([Statement::ReturnStatement(only)]) => only.argument.as_ref().is_some_and(creates_require),
                _ => false,
            }
        }
        _ => false,
    }
}

/// `exports`, or `module.exports`.
fn is_exports(expr: &Expression) -> bool {
    expr.is_specific_id("exports") || expr.is_specific_member_access("module", "exports")
}

/// Whether `node` mentions `exports` anywhere: the test for a Babel re-export loop.
fn mentions_exports(visit: impl FnOnce(&mut Mentions)) -> bool {
    let mut mentions = Mentions::default();
    visit(&mut mentions);
    mentions.0
}

#[derive(Default)]
struct Mentions(bool);

impl<'a> Visit<'a> for Mentions {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if it.name == "exports" {
            self.0 = true;
        }
    }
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

    fn keys(&mut self, object: &ObjectExpression) {
        for property in &object.properties {
            match property {
                ObjectPropertyKind::ObjectProperty(property) => match property.key.static_name() {
                    Some(name) => self.export(&name),
                    None => self.opaque = true,
                },
                ObjectPropertyKind::SpreadProperty(spread) => self.source(&spread.argument),
            }
        }
    }

    /// `expr` is what `module.exports` becomes, or is merged into it: its names are this file's.
    fn source(&mut self, expr: &Expression) {
        if let Some(spec) = required(expr) {
            self.reexport(spec);
            return;
        }
        match expr.get_inner_expression() {
            // react's index.js: one build or the other, whichever NODE_ENV picks. Both are read.
            Expression::ConditionalExpression(choice) => {
                self.source(&choice.consequent);
                self.source(&choice.alternate);
            }
            Expression::LogicalExpression(either) => {
                self.source(&either.left);
                self.source(&either.right);
            }
            Expression::SequenceExpression(sequence) => {
                if let Some(last) = sequence.expressions.last() {
                    self.source(last);
                }
            }
            Expression::ObjectExpression(object) => self.keys(object),
            Expression::Identifier(local) => {
                if local.name != "exports" && !self.handed.iter().any(|seen| seen == local.name.as_str()) {
                    self.handed.push(local.name.to_string());
                }
            }
            Expression::CallExpression(call) if call.callee.is_specific_member_access("Object", "assign") => {
                for argument in &call.arguments {
                    match argument.as_expression() {
                        Some(argument) => self.source(argument),
                        None => self.opaque = true,
                    }
                }
            }
            // esbuild's `module.exports = __toCommonJS(src_exports)`: the names come from its
            // `__export(src_exports, { .. })`, which is read where it is called.
            Expression::CallExpression(call) if call.callee.is_specific_id("__toCommonJS") => {}
            // A function or a class has no names of its own: what it carries is assigned as
            // `module.exports.name = ..`, which is read where it is written.
            Expression::FunctionExpression(_)
            | Expression::ArrowFunctionExpression(_)
            | Expression::ClassExpression(_)
            | Expression::StringLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BooleanLiteral(_)
            | Expression::NullLiteral(_)
            | Expression::TemplateLiteral(_)
            | Expression::ArrayExpression(_) => {}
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
}

impl<'a> Visit<'a> for Scan {
    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let BindingPatternKind::BindingIdentifier(id) = &it.id.kind
            && let Some(init) = &it.init
            && creates_require(init)
            && !self.created.iter().any(|name| name == id.name.as_str())
        {
            self.created.push(id.name.to_string());
        }
        if let BindingPatternKind::BindingIdentifier(id) = &it.id.kind
            && let Some(init) = &it.init
            && let Some(spec) = required(init)
        {
            self.bound.push((id.name.to_string(), spec));
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        if NAMES.contains(&it.name.as_str()) {
            self.free_name = true;
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        // `__export(require("./x"))`, `__exportStar(require("./x"), exports)`, `tslib.__exportStar(...)`:
        // the names of the required file are names of this one.
        let helper = match &call.callee {
            Expression::Identifier(callee) => Some(callee.name.as_str()),
            Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
            _ => None,
        };
        let argument = |index: usize| call.arguments.get(index).and_then(|argument| argument.as_expression());
        if matches!(helper, Some("__export" | "__exportStar"))
            && let Some(first) = argument(0)
            && let Some(spec) = required(first)
        {
            self.reexport(spec);
        }
        // esbuild: `__export(target, { name: () => name, .. })` and `__reExport(target, require("x"))`.
        if helper == Some("__export")
            && let Some(Expression::ObjectExpression(object)) = argument(1)
        {
            self.keys(object);
        }
        if helper == Some("__reExport")
            && let Some(second) = argument(1)
        {
            self.source(second);
        }
        // `Object.defineProperty(exports, "name", { get() { .. } })`: TypeScript's and Babel's getters.
        if call.callee.is_specific_member_access("Object", "defineProperty")
            && argument(0).is_some_and(is_exports)
        {
            match argument(1).map(Expression::get_inner_expression) {
                Some(Expression::StringLiteral(name)) => self.export(&name.value),
                _ => self.opaque = true,
            }
        }
        if call.callee.is_specific_member_access("Object", "defineProperties")
            && argument(0).is_some_and(is_exports)
        {
            match argument(1).map(Expression::get_inner_expression) {
                Some(Expression::ObjectExpression(object)) => self.keys(object),
                _ => self.opaque = true,
            }
        }
        // `Object.assign(exports, require("./x"), { a })`: everything after the target lands on it.
        if call.callee.is_specific_member_access("Object", "assign") && argument(0).is_some_and(is_exports) {
            for argument in call.arguments.iter().skip(1) {
                match argument.as_expression() {
                    Some(argument) => self.source(argument),
                    None => self.opaque = true,
                }
            }
        }
        // Babel's re-export: `Object.keys(_x).forEach(function (key) { .. exports[key] = _x[key] .. })`.
        if let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression()
            && member.property.name == "forEach"
            && let Expression::CallExpression(keys) = member.object.get_inner_expression()
            && keys.callee.is_specific_member_access("Object", "keys")
            && let Some(source) = keys.arguments.first().and_then(|argument| argument.as_expression())
            && let Some(callback) = argument(0)
            && mentions_exports(|mentions| mentions.visit_expression(callback))
        {
            self.source(source);
        }
        // `(() => createRequire(import.meta.url))()("x")`: rolldown inlines its `__require` where
        // it is used once. The require is made and called in one expression, so the call is filed
        // under a name no binding can have, which counts as created. Only that shape, an arrow or
        // function called on the spot: a plain `createRequire(import.meta.url)("x")` is written by
        // hand, usually on a path taken only on some platform, and stays a call that is resolved
        // where it runs.
        if call.arguments.len() == 1
            && let Argument::StringLiteral(text) = &call.arguments[0]
            && let Expression::CallExpression(maker) = call.callee.get_inner_expression()
            && matches!(
                maker.callee.get_inner_expression(),
                Expression::ArrowFunctionExpression(_) | Expression::FunctionExpression(_)
            )
            && creates_require(call.callee.get_inner_expression())
        {
            let call = (INLINE_CREATED.to_owned(), text.value.to_string());
            if !self.calls.contains(&call) {
                self.calls.push(call);
            }
            if !self.created.iter().any(|name| name == INLINE_CREATED) {
                self.created.push(INLINE_CREATED.to_owned());
            }
        }
        if let Expression::Identifier(callee) = &call.callee
            && call.arguments.len() == 1
            && let Argument::StringLiteral(text) = &call.arguments[0]
        {
            let spec = text.value.to_string();
            let call = (callee.name.to_string(), spec.clone());
            if !self.calls.contains(&call) {
                self.calls.push(call);
            }
            if callee.name == "require" && !self.requires.contains(&spec) {
                self.requires.push(spec);
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_assignment_expression(&mut self, assign: &AssignmentExpression<'a>) {
        match &assign.left {
            AssignmentTarget::StaticMemberExpression(member) => {
                if is_exports(&member.object) {
                    self.export(member.property.name.as_str());
                }
                // `module.exports = ..`: whatever it is, its names are the file's.
                if member.object.is_specific_id("module") && member.property.name == "exports" {
                    self.source(&assign.right);
                }
            }
            AssignmentTarget::ComputedMemberExpression(member) if is_exports(&member.object) => {
                match member.static_property_name() {
                    Some(name) => self.export(name.as_str()),
                    // `exports[key] = ..`: a name the scan cannot know.
                    None => self.opaque = true,
                }
            }
            _ => {}
        }
        walk::walk_assignment_expression(self, assign);
    }
}

/// What a CommonJS file offers to an `import`: the names the scan found, its own and those of the
/// files it hands on, and whether there is more to it than that.
#[derive(Clone, Default)]
pub struct Shape {
    pub names: Vec<String>,
    pub opaque: bool,
}

/// Which of the five names `program` uses without declaring them itself.
fn unresolved_names(program: &Program) -> Vec<&'static str> {
    let semantic = SemanticBuilder::new().build(program).semantic;
    let scoping = semantic.scoping();
    NAMES
        .into_iter()
        .filter(|name| scoping.root_unresolved_references().keys().any(|key| **key == **name))
        .collect()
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
    let modified = if crate::vfs::contains(path) { None } else { std::fs::metadata(path).and_then(|meta| meta.modified()).ok() };
    if let Some(cached) = SHAPES.with(|shapes| {
        shapes
            .borrow()
            .get(path)
            .filter(|(at, _)| *at == modified)
            .map(|(_, shape)| shape.clone())
    }) {
        return cached;
    }
    // A cycle of files handing each other on: the names come from the first visit, and the one
    // that comes back round adds nothing.
    if seen.iter().any(|visited| visited == path) || seen.len() > 16 {
        return Some(Shape::default());
    }
    seen.push(path.to_owned());
    let shape = crate::vfs::fs_read_to_string(path).ok().and_then(|code| {
        // None of the names a CommonJS file reads: not one, and no parse is needed to say so.
        if !path.ends_with(".cjs") && !NAMES.iter().any(|name| code.contains(name)) {
            return None;
        }
        crate::compile::count_parse(path, "commonjs shape");
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, &code, SourceType::unambiguous())
            .with_options(ParseOptions {
                parse_regular_expression: false,
                allow_return_outside_function: true,
                ..ParseOptions::default()
            })
            .parse();
        if parsed.panicked || !parsed.errors.is_empty() || parsed.module_record.has_module_syntax {
            return None;
        }
        if !path.ends_with(".cjs") && unresolved_names(&parsed.program).is_empty() {
            return None;
        }
        let mut scan = Scan::default();
        scan.visit_program(&parsed.program);
        scan.settle();
        Some(followed(path, scan, seen))
    });
    seen.pop();
    SHAPES.with(|shapes| shapes.borrow_mut().insert(path.to_owned(), (modified, shape.clone())));
    shape
}

/// The names of a scanned file, with those of the files it hands on added: a file handed on that is
/// not CommonJS, or not found, leaves the file opaque.
fn followed(path: &str, scan: Scan, seen: &mut Vec<String>) -> Shape {
    let mut shape = Shape { names: scan.exports, opaque: scan.opaque };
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

/// Every specifier the text writes after a `from`, without parsing it: a superset of the ones
/// `import .. from` and `export .. from` name, since a `from` in a string counts too. `None` when
/// the text has a `from` this cannot read for certain -- a comment or an escape where the string
/// would be -- and only a parse can say.
fn imported_from(code: &str) -> Option<Vec<&str>> {
    let bytes = code.as_bytes();
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80;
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
            // `from /* .. */ 'x'`: a declaration with a comment in it, or a division. Either way,
            // the parse decides.
            Some(b'/') => return None,
            _ => {}
        }
    }
    Some(found)
}

/// An ES module's imports of CommonJS files the scan cannot read to the end, turned into reads off
/// `module.exports` after it has run.
///
/// `import { x } from './opaque.cjs'` is linked before any CommonJS runs, so a name the scan did
/// not find is not an export, and the link fails -- for a name that will be there. For such a
/// file (see `Shape::opaque`) the import becomes the default import, which is `module.exports`,
/// and each name a `const` read off it at the top of the module: by then the file has run, as it
/// has for any import. `import * as ns` becomes an object of the same names plus `default`.
/// A file the scan reads completely keeps real imports, and a name it does not have stays a link
/// error, as in node.
///
/// `keep` says which specifiers are modules the engine already knows: those are left alone.
fn interop(path: &str, code: &str, program: &Program, keep: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut edits: Vec<(u32, u32, String)> = Vec::new();
    let mut prelude = String::new();
    let mut count = 0;
    let opaque = |spec: &str| opaque(path, spec, keep);
    for statement in &program.body {
        match statement {
            Statement::ImportDeclaration(import) => {
                if import.import_kind == ImportOrExportKind::Type || import.phase.is_some() {
                    continue;
                }
                let Some(specifiers) = &import.specifiers else { continue };
                if specifiers.is_empty()
                    || specifiers
                        .iter()
                        .all(|specifier| matches!(specifier, ImportDeclarationSpecifier::ImportDefaultSpecifier(_)))
                    || !opaque(&import.source.value)
                {
                    continue;
                }
                let local = format!("__xcjs{count}");
                count += 1;
                for specifier in specifiers {
                    match specifier {
                        ImportDeclarationSpecifier::ImportSpecifier(named) => {
                            if named.import_kind == ImportOrExportKind::Type {
                                continue;
                            }
                            let imported = named.imported.name();
                            let read = if imported == "default" {
                                local.clone()
                            } else {
                                format!("{local}[{}]", quote(&imported))
                            };
                            prelude.push_str(&format!("const {}={read};", named.local.name));
                        }
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => {
                            prelude.push_str(&format!("const {}={local};", default.local.name));
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(namespace) => {
                            prelude.push_str(&format!(
                                "const {}=Object.freeze(Object.assign(Object.create(null,{{[Symbol.toStringTag]:{{value:'Module'}}}}),{local},{{default:{local}}}));",
                                namespace.local.name
                            ));
                        }
                    }
                }
                let span = import.span;
                edits.push((span.start, span.end, format!("import {local} from {};", quote(&import.source.value))));
            }
            Statement::ExportNamedDeclaration(export) => {
                let Some(source) = &export.source else { continue };
                if export.export_kind == ImportOrExportKind::Type
                    || export.specifiers.is_empty()
                    || !opaque(&source.value)
                {
                    continue;
                }
                let local = format!("__xcjs{count}");
                count += 1;
                let mut names = Vec::new();
                for (index, specifier) in export.specifiers.iter().enumerate() {
                    if specifier.export_kind == ImportOrExportKind::Type {
                        continue;
                    }
                    let imported = specifier.local.name();
                    let read = if imported == "default" {
                        local.clone()
                    } else {
                        format!("{local}[{}]", quote(&imported))
                    };
                    prelude.push_str(&format!("const {local}_{index}={read};"));
                    let exported = match &specifier.exported {
                        ModuleExportName::StringLiteral(text) => quote(&text.value),
                        other => export_name(&other.name()),
                    };
                    names.push(format!("{local}_{index} as {exported}"));
                }
                edits.push((
                    export.span.start,
                    export.span.end,
                    format!("import {local} from {};export {{{}}};", quote(&source.value), names.join(",")),
                ));
            }
            _ => {}
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() + prelude.len() + 64);
    // The reads go first: imports are hoisted, so by the first statement every imported file has
    // run. A hashbang has to stay the first line.
    let start = if code.starts_with("#!") { code.find('\n').map_or(code.len(), |end| end + 1) } else { 0 };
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
///
/// That require runs in `runtime/js/module.js`, and it is a plain call: it cannot load a file while
/// code is running any more than the shell's require can. So the same thing is done: every
/// `name("literal")` whose `name` was bound to a `createRequire(...)` result is imported up front,
/// and its namespace is filed under the path it resolves to (or the specifier, for a name the engine
/// knows) in a table that require reads. A specifier that resolves to nothing is not imported: the
/// call throws MODULE_NOT_FOUND where it is written, as it would in node.
///
/// The paths are resolved against the file itself, which is what `createRequire(import.meta.url)`
/// and `createRequire(__filename)` ask for. A require made for some other place looks its paths up
/// in the same table and finds them only if they are the same files.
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
        if entries.iter().any(|(seen, _): &(String, usize)| seen == &key) {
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
    let identifier = chars.next().is_some_and(|c| c == '_' || c == '$' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c == '$' || c.is_alphanumeric());
    if identifier { name.to_owned() } else { quote(name) }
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
///
/// `keep` says which specifiers are names the engine already knows (the shipped modules), which are
/// imported as written. `optional` says which ones the requiring package declares it can live
/// without: those get no static import at all, and the `require` that asks for one throws where it
/// is written, which is the only place a `try/catch` can take it -- a static import is linked
/// before any of the file runs. `main` says the file is the one the program started at: it becomes
/// `require.main`, with the id `.`.
pub fn wrap(
    path: &str,
    code: &str,
    keep: &dyn Fn(&str) -> bool,
    optional: &dyn Fn(&str) -> bool,
    main: bool,
) -> Option<String> {
    let cjs_name = path.ends_with(".cjs");
    if !cjs_name && !NAMES.iter().any(|name| code.contains(name)) && !code.contains("createRequire") {
        // A file that never writes any of the CommonJS names is not CommonJS, wants no `require`
        // and builds none, so all the parse below could find is an import of an opaque CommonJS
        // file. When no `from` in the text names one, the file is left alone without a parse --
        // which is every plain ES module, and every bundle that imports only what the runtime ships.
        if !code.contains("import") && !code.contains("export") {
            return None;
        }
        if imported_from(code).is_some_and(|specs| !specs.iter().any(|spec| opaque(path, spec, keep))) {
            return None;
        }
    }
    let allocator = Allocator::default();
    let parse = |source_type: SourceType, allow_return: bool| {
        crate::compile::count_parse(path, "commonjs");
        Parser::new(&allocator, code, source_type)
            .with_options(ParseOptions {
                parse_regular_expression: false,
                allow_return_outside_function: allow_return,
                ..ParseOptions::default()
            })
            .parse()
    };
    // A CommonJS file may `return` at its top; a module may `await` at its top, and the parser
    // allows the one only by giving up the other. So the file is read as either, and when that fails
    // it is read once more as a module: a bundle that inlines a dynamic import awaits it at the top
    // (rolldown's single-file output does), and its `createRequire` has to be found all the same.
    let mut parsed = parse(SourceType::unambiguous(), true);
    if (parsed.panicked || !parsed.errors.is_empty()) && !cjs_name {
        parsed = parse(SourceType::mjs(), false);
    }
    if parsed.panicked || !parsed.errors.is_empty() {
        return None;
    }
    let is_module = parsed.module_record.has_module_syntax;
    // An import of a CommonJS file whose names the scan cannot all read becomes a read off its
    // module.exports, so a name the file does have is found.
    let rewritten = if is_module { interop(path, code, &parsed.program, keep) } else { None };
    let code = rewritten.as_deref().unwrap_or(code);
    let unresolved = unresolved_names(&parsed.program);
    let wants_require = unresolved.contains(&"require");
    let is_cjs = !is_module && (cjs_name || !unresolved.is_empty());
    let mut scan = Scan::default();
    scan.visit_program(&parsed.program);
    let created = created_requires(path, &scan, keep);
    if !is_cjs && !(is_module && wants_require) {
        // A module that only builds its own require with createRequire: it needs no shell, just
        // the files that require asks for, loaded before it runs.
        if created.is_empty() {
            return rewritten;
        }
        return Some(format!("{created}{code}"));
    }
    scan.settle();
    // The names of the files this one hands on are its names too: `module.exports = require(..)`.
    let names = followed(path, Scan { exports: scan.exports.clone(), reexports: scan.reexports.clone(), ..Scan::default() }, &mut vec![path.to_owned()]).names;

    let mut shell = created;
    let mut table = Vec::new();
    // Specifiers with no static import, and why: the call site throws this, so a file that guards a
    // require with try/catch keeps working when the package is not installed.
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
                // Declared optional by the package that wrote it: nothing is installed for it and
                // nothing is linked, because the require is allowed to fail. A '#name' the package's
                // imports do not define, an unshipped 'node:*' builtin, a missing local path, or an
                // unprovided non-remote scheme (e.g. 'bun:sqlite') is the same: a conditional
                // `try { require(...) } catch {}` or unused helper rejects at call time rather than
                // failing static module linking.
                Err(reason)
                    if optional(spec)
                        || spec.starts_with('#')
                        || spec.starts_with("node:")
                        || is_local_or_unprovided_scheme(spec) =>
                {
                    if !absent.iter().any(|entry: &(String, String)| &entry.0 == spec) {
                        absent.push((spec.clone(), reason));
                    }
                    continue;
                }
                // Not optional: left to the loader, which may install the package on demand.
                Err(_) => spec.clone(),
            }
        };
        shell.push_str(&format!("import * as __d{index} from {};", quote(&key)));
        table.push(format!("[{},[__d{index},{},{is_cjs_dep}]]", quote(spec), quote(&key)));
        index += 1;
    }
    let quoted = quote(path);
    // The module table lives in runtime/js/module.js, shared with createRequire and node:module:
    // `__rt.record` is this file's entry in it, `__rt.load` what every require of a file goes
    // through, so `require.cache` is the table and not a copy of it.
    shell.push_str(
        "const __rt=globalThis[Symbol.for('xmas.cjs.rt')];const __r=(globalThis[Symbol.for('xmas.cjs')]??=new Map());",
    );
    if is_cjs {
        let directory = path.rsplit_once('/').map_or(".", |(directory, _)| directory);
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
    // One require per module, so the files it asks for are that module's children. A specifier the
    // scan did not see is looked up when the call is made: a file some require already loaded is
    // in the table, and that is enough.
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
         try{{return __xmas_require_resolve({quoted},k);}}catch(e){{throw Object.assign(new Error(e&&e.message?e.message:`Cannot resolve '${{k}}'`),{{code:'MODULE_NOT_FOUND'}});}}}};\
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
    // Live ESM bindings updated by `module.__sync()` whenever `module.__exec()` finishes.
    // Numbered locals exported as aliases keep identifiers out of module scope so CJS exports like
    // `String` never shadow globals in TDZ (linkedom's cjs/shared/utils.js).
    shell.push_str("let __xdef;\nexport {__xdef as default};\n");
    for (index, name) in names.iter().enumerate() {
        if name == "default" {
            continue;
        }
        shell.push_str(&format!("let __xe{index};\nexport {{__xe{index} as {}}};\n", export_name(name)));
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
    // The body is a function of its module: the shell's own record runs it first, and a module made
    // fresh after `delete require.cache[file]` runs it again with a require of its own.
    shell.push_str("const __body=function(exports,require,module,__filename,__dirname){");
    shell.push_str(code);
    shell.push_str(&format!(
        "\n}};\
         __rt.define({quoted},__m=>{{__body.call(__m.exports,__m.exports,__mkreq(__m),__m,__filename,__dirname)}});\
         module.__exec=()=>{{if(module.__started)return module.exports;module.__started=true;let __xok=false;\
         try{{__body.call(module.exports,exports,require,module,__filename,__dirname);module.loaded=true;__xok=true;\
         }}finally{{if(!__xok)__rt.drop(module);module.__sync();}}return module.exports;}};\n",
    ));
    // Defer execution if any transitive CJS dependency is still in ESM evaluation (TDZ), so the
    // outermost cycle root invokes `__exec()` top-down in Node require order and then drains any
    // remaining members of the strongly connected component.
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
            assert!(is_local_or_unprovided_scheme(spec), "expected true for {spec}");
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
            assert!(!is_local_or_unprovided_scheme(spec), "expected false for {spec}");
        }
    }
}
