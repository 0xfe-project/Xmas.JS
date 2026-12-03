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
//! - A cycle hands back the exports object as it is at that moment, like node, except that each file's
//!   dependencies have all run before its own body starts.
//! - The body is module code, so it is strict: `with`, octal literals and `arguments.callee` do not parse.
//!
//! A file is wrapped when it has no `import` or `export` and uses `require`, `module`, `exports`,
//! `__filename` or `__dirname` without declaring it, or is called `.cjs`. A module that calls a free
//! `require` gets just that function (as in LLRT), with no shell and no `module` or `exports`.

use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Argument, AssignmentExpression, AssignmentTarget, BindingPatternKind, CallExpression, Expression,
    IdentifierReference, ObjectPropertyKind, PropertyKey, VariableDeclarator,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;

const NAMES: [&str; 5] = ["require", "module", "exports", "__filename", "__dirname"];

/// Names a CommonJS file can be imported by, beyond `default`.
///
/// Read off the source: `exports.name = ...`, `exports['name'] = ...`, and the keys of an object
/// literal assigned to `module.exports`. That is a scan, not an analysis -- a name added by a loop
/// or a computed key is not found, and a name that is written and then deleted is still offered.
/// Node's own interop has the same shape of answer for the same reason.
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
}

impl Scan {
    fn export(&mut self, name: &str) {
        if is_export_name(name) && !self.exports.iter().any(|seen| seen == name) {
            self.exports.push(name.to_owned());
        }
    }
}

impl<'a> Visit<'a> for Scan {
    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let BindingPatternKind::BindingIdentifier(id) = &it.id.kind
            && let Some(Expression::CallExpression(call)) = &it.init
        {
            let callee = match &call.callee {
                Expression::Identifier(callee) => Some(callee.name.as_str()),
                Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
                _ => None,
            };
            if callee == Some("createRequire") && !self.created.iter().any(|name| name == id.name.as_str()) {
                self.created.push(id.name.to_string());
            }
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
        if matches!(helper, Some("__export" | "__exportStar"))
            && let Some(Argument::CallExpression(inner)) = call.arguments.first()
            && matches!(&inner.callee, Expression::Identifier(callee) if callee.name == "require")
            && let Some(Argument::StringLiteral(text)) = inner.arguments.first()
        {
            let spec = text.value.to_string();
            if !self.reexports.contains(&spec) {
                self.reexports.push(spec);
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
        if let AssignmentTarget::StaticMemberExpression(member) = &assign.left {
            let on = match &member.object {
                Expression::Identifier(identifier) => Some(identifier.name.as_str()),
                _ => None,
            };
            let field = member.property.name.as_str();
            if on == Some("exports") {
                self.export(field);
            }
            // `module.exports = { a, b }`: the keys are the names the file offers.
            if on == Some("module")
                && field == "exports"
                && let Expression::ObjectExpression(object) = &assign.right
            {
                for property in &object.properties {
                    match property {
                        ObjectPropertyKind::ObjectProperty(property) if !property.computed => {
                            match &property.key {
                                PropertyKey::StaticIdentifier(key) => self.export(&key.name),
                                PropertyKey::StringLiteral(key) => self.export(&key.value),
                                _ => {}
                            }
                        }
                        ObjectPropertyKind::SpreadProperty(_) => {}
                        _ => {}
                    }
                }
            }
        }
        walk::walk_assignment_expression(self, assign);
    }
}

/// The export names of a CommonJS file that another one re-exports, followed through its own
/// re-exports a few levels deep.
fn reexported_names(path: &str, depth: usize) -> Vec<String> {
    if depth > 4 || !(path.ends_with(".js") || path.ends_with(".cjs")) {
        return Vec::new();
    }
    let Ok(code) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &code, SourceType::unambiguous())
        .with_options(ParseOptions {
            parse_regular_expression: false,
            allow_return_outside_function: true,
            ..ParseOptions::default()
        })
        .parse();
    if parsed.panicked || !parsed.errors.is_empty() || parsed.module_record.has_module_syntax {
        return Vec::new();
    }
    let mut scan = Scan::default();
    scan.visit_program(&parsed.program);
    let mut names = scan.exports.clone();
    for spec in &scan.reexports {
        if let Ok(target) = crate::resolve::resolve_require(path, spec) {
            names.extend(reexported_names(&target, depth + 1));
        }
    }
    names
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
/// before any of the file runs.
pub fn wrap(
    path: &str,
    code: &str,
    keep: &dyn Fn(&str) -> bool,
    optional: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let cjs_name = path.ends_with(".cjs");
    if !cjs_name && !NAMES.iter().any(|name| code.contains(name)) && !code.contains("createRequire") {
        return None;
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, code, SourceType::unambiguous())
        .with_options(ParseOptions {
            parse_regular_expression: false,
            allow_return_outside_function: true,
            ..ParseOptions::default()
        })
        .parse();
    if parsed.panicked || !parsed.errors.is_empty() {
        return None;
    }
    let is_module = parsed.module_record.has_module_syntax;
    // Which of the five names the file uses without declaring them itself.
    let unresolved: Vec<&str> = {
        let semantic = SemanticBuilder::new().build(&parsed.program).semantic;
        let scoping = semantic.scoping();
        NAMES
            .into_iter()
            .filter(|name| {
                scoping
                    .root_unresolved_references()
                    .keys()
                    .any(|key| key.to_string() == *name)
            })
            .collect()
    };
    let wants_require = unresolved.contains(&"require");
    let is_cjs = !is_module && (cjs_name || !unresolved.is_empty());
    let mut scan = Scan::default();
    scan.visit_program(&parsed.program);
    let created = created_requires(path, &scan, keep);
    if !is_cjs && !(is_module && wants_require) {
        // A module that only builds its own require with createRequire: it needs no shell, just
        // the files that require asks for, loaded before it runs.
        return (!created.is_empty()).then(|| format!("{created}{code}"));
    }
    for spec in scan.reexports.clone() {
        if let Ok(target) = crate::resolve::resolve_require(path, &spec) {
            for name in reexported_names(&target, 0) {
                scan.export(&name);
            }
        }
    }

    let mut shell = created;
    let mut table = Vec::new();
    // Specifiers with no static import, and why: the call site throws this, so a file that guards a
    // require with try/catch keeps working when the package is not installed.
    let mut absent = Vec::new();
    let mut index = 0;
    for spec in scan.requires.iter() {
        let key = if keep(spec) {
            spec.clone()
        } else {
            match crate::resolve::resolve_require(path, spec) {
                Ok(target) => target,
                // Declared optional by the package that wrote it: nothing is installed for it and
                // nothing is linked, because the require is allowed to fail. A '#name' the package's
                // imports do not define is the same: no install can supply it, so the require throws
                // ERR_PACKAGE_IMPORT_NOT_DEFINED where it is written.
                Err(reason) if optional(spec) || spec.starts_with('#') => {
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
        table.push(format!("[{},[__d{index},{}]]", quote(spec), quote(&key)));
        index += 1;
    }
    let quoted = quote(path);
    shell.push_str(concat!(
        "const __r=(globalThis[Symbol.for('xmas.cjs')]??=new Map());",
        "const __g=k=>{let m=__r.get(k);if(!m){m={exports:{},id:k};__r.set(k,m)}return m};",
    ));
    if is_cjs {
        let directory = path.rsplit_once('/').map_or(".", |(directory, _)| directory);
        shell.push_str(&format!(
            "const module=__g({quoted});module.filename={quoted};module.cjs=true;\
             const exports=module.exports;const __filename={quoted};const __dirname={};",
            quote(directory),
        ));
    }
    shell.push_str(&format!("const __deps=new Map([{}]);", table.join(",")));
    let absent: Vec<String> = absent
        .iter()
        .map(|(spec, reason)| format!("[{},{}]", quote(spec), quote(reason)))
        .collect();
    shell.push_str(&format!("const __absent=new Map([{}]);", absent.join(",")));
    shell.push_str(concat!(
        "const require=s=>{const d=__deps.get(s);",
        "if(!d){const why=__absent.get(s);",
        "throw Object.assign(new Error(why??`Cannot find module '${s}': require is resolved by static scan, so the specifier must be a string literal`),{code:'MODULE_NOT_FOUND'});}",
        "const[ns,k]=d;const m=__r.get(k);if(m&&m.cjs)return m.exports;",
        "if(k.endsWith('.json'))return ns.default;",
        "if(k[0]!=='/'&&k[1]!==':')return ns.default??ns;",
        "try{void ns.default;return ns}catch(e){if(e instanceof ReferenceError)return __g(k).exports;throw e}};",
    ));
    if !is_cjs {
        shell.push_str(code);
        return Some(shell);
    }
    shell.push_str(";(function(exports,require,module,__filename,__dirname){");
    shell.push_str(code);
    shell.push_str("\n}).call(module.exports,exports,require,module,__filename,__dirname);module.loaded=true;\n");
    // Each name the file was seen to export is also a module export, so an \`import { x } from\`
    // of a CommonJS file finds something. The names are read before any of them exist, so they
    // have to be collected in a way that does not fail: \`export let x = e.x\` does, which is why
    // these go through a local first.
    if !scan.exports.is_empty() {
        shell.push_str("const __exports=module.exports;\n");
        // The name a CommonJS file exports is not a name this shell may declare. `export const
        // String = __exports.String` puts a module-scoped String in scope for the rest of the
        // module, and the file's own body has already run by the time these initialize -- so every
        // read of String in that body is the start of its temporal dead zone, not the global.
        // linkedom's cjs/shared/utils.js exports exactly that name, and requiring it failed with
        // "String is not initialized". Numbered locals exported as aliases declare nothing in the
        // module's scope, so no name a CommonJS file happens to export can shadow a global again.
        for (index, name) in scan.exports.iter().enumerate() {
            shell.push_str(&format!("const __e{index}=__exports[{}];\n", quote(name)));
        }
        for (index, name) in scan.exports.iter().enumerate() {
            // `export default module.exports` below is the default this shell already gives.
            if name == "default" {
                continue;
            }
            shell.push_str(&format!("export {{__e{index} as {name}}};\n"));
        }
    }
    shell.push_str("export default module.exports;\n");
    Some(shell)
}
