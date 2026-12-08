//! Module table: the engine only recognizes source code that has already been compiled; this layer handles "where it goes after compilation".
//!
//! Async resolution, caching, and JS hooks are all in a higher layer (the loader); here we only keep a static table,
//! so the request path does not need to touch the compiler again, nor does it need await.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use quickjs_oxide::engine::api::core::{
    ModuleImportAttributes, ModuleLoader, ModuleScope, ModuleSource, NativeErrorKind, Value,
};

use crate::compile::{Kind, compile, kind_of};

/// A module's exports by name, in the order they were given.
type Exports = Vec<(String, Value)>;

#[derive(Debug)]
pub struct Module {
    pub specifier: String,
    pub path: String,
    pub kind: Kind,
    pub code: String,
    /// Whether it has gone through the compiler. Pure js passthrough is false.
    pub compiled: bool,
}

#[derive(Clone)]
pub struct Modules {
    sources: Rc<RefCell<BTreeMap<String, Rc<Module>>>>,
    /// The names the engine itself knows: registered as module definitions rather than as source
    /// (every `node:` module this runtime ships). The loader must leave those alone.
    native: Rc<RefCell<BTreeSet<String>>>,
    /// Modules an embedder handed over as values (a realm's `provide`), in the loader's terms.
    ///
    /// The same values are also defined in the engine, which is what makes a replacement visible to
    /// an import that came earlier. This table exists for the window before that happens: a
    /// `provide` followed by an `evaluate` in one turn loads the entry module while the engine is
    /// still entered, and this is what answers it.
    provided: Rc<RefCell<BTreeMap<String, Exports>>>,
    /// Specifiers somebody else already resolved, keyed by the module that wrote them.
    ///
    /// A module compiled from a string (xmas:realm, whose caller linked the graph itself) does not
    /// have its imports resolved by `crate::resolve`: the caller says which module each specifier
    /// stands for. That is what this table is, and it is asked before anything else, because the
    /// specifier may well name a real file or a module this runtime ships and the answer must still
    /// be the caller's.
    aliases: Rc<RefCell<BTreeMap<(String, String), String>>>,
    /// Which xmas:realm each module compiled or provided for one belongs to.
    ///
    /// A realm's modules live in the same table as everything else, under names that cannot
    /// collide, so this is how the loader knows whose `provide` an import inside one of them reads.
    owners: Rc<RefCell<BTreeMap<String, usize>>>,
    /// What a realm's `provide` made of a specifier: the realm, the name it wrote, and the name the
    /// values were filed under.
    ///
    /// Per realm, not per driver: two realms providing "eta" are two modules, and an import inside
    /// either answers with its own. A provide never touches the names every other realm reads.
    scoped: Rc<RefCell<BTreeMap<(usize, String), String>>>,
    /// What `import.meta` needs beyond a module's own path: the entry, and the environment.
    /// Shared, so the answer does not change between the first module and the last one compiled.
    context: Rc<RefCell<crate::meta::Context>>,
}

impl Default for Modules {
    fn default() -> Self {
        Self::new()
    }
}

impl Modules {
    pub fn new() -> Self {
        Modules {
            sources: Rc::new(RefCell::new(BTreeMap::new())),
            native: Rc::new(RefCell::new(BTreeSet::new())),
            provided: Rc::new(RefCell::new(BTreeMap::new())),
            aliases: Rc::new(RefCell::new(BTreeMap::new())),
            owners: Rc::new(RefCell::new(BTreeMap::new())),
            scoped: Rc::new(RefCell::new(BTreeMap::new())),
            context: Rc::new(RefCell::new(crate::meta::Context::default())),
        }
    }

    /// Record that `name` is a module the engine defines itself, so resolution does not go looking
    /// for a file of that name. Every place that defines a module (crate::modules and the test
    /// harness) says so here; the loader cannot see the engine's own registry.
    pub fn declare_native(&self, name: &str) {
        self.native.borrow_mut().insert(name.to_owned());
    }

    pub fn is_native(&self, name: &str) -> bool {
        self.native.borrow().contains(name)
    }

    /// Every name the engine defines itself, in order. The type definitions in types/ are checked
    /// against this list (runtime/tests/types.rs).
    pub fn native_names(&self) -> Vec<String> {
        self.native.borrow().iter().cloned().collect()
    }

    /// Makes `exports` importable as `name` before the engine is free to define it.
    ///
    /// From here on the name means these values for this driver: a package of the same name on disk
    /// is not looked for. That is the point -- an embedder providing "eta" means it -- but it also
    /// means a name cannot be given back.
    pub fn provide(&self, name: &str, exports: Vec<(String, Value)>) {
        self.provided.borrow_mut().insert(name.to_owned(), exports);
    }

    /// Records that `specifier`, written in the module `referrer`, stands for the module `name`.
    pub fn alias(&self, referrer: &str, specifier: &str, name: &str) {
        self.aliases.borrow_mut().insert(
            (referrer.to_owned(), specifier.to_owned()),
            name.to_owned(),
        );
    }

    /// Records that the module `name` was made for realm `realm`.
    pub fn own(&self, name: &str, realm: usize) {
        self.owners.borrow_mut().insert(name.to_owned(), realm);
    }

    /// The realm the module `name` was made for, if it was made for one.
    pub fn owner(&self, name: &str) -> Option<usize> {
        self.owners.borrow().get(name).copied()
    }

    /// Realm `realm`'s `provide`: `specifier`, imported from any module of that realm, is the
    /// module `name`, whose values are `exports`. Nothing outside the realm sees it.
    pub fn provide_in(&self, realm: usize, specifier: &str, name: &str, exports: Exports) {
        self.provide(name, exports);
        self.own(name, realm);
        self.scoped
            .borrow_mut()
            .insert((realm, specifier.to_owned()), name.to_owned());
    }

    /// The module realm `realm` provided as `specifier`, if it did.
    pub fn scoped(&self, realm: usize, specifier: &str) -> Option<String> {
        self.scoped
            .borrow()
            .get(&(realm, specifier.to_owned()))
            .cloned()
    }

    /// Forgets everything held for realm `realm`: its compiled sources, the values it provided
    /// (and with them whatever host callbacks they hold), its aliases and its provide table.
    ///
    /// Called when the realm is killed or collected. A module the engine already linked keeps
    /// working -- the engine holds its own copy -- but nothing here grows with realms that are
    /// gone.
    pub fn release(&self, realm: usize) {
        let names: BTreeSet<String> = {
            let mut owners = self.owners.borrow_mut();
            let names = owners
                .iter()
                .filter(|(_, owner)| **owner == realm)
                .map(|(name, _)| name.clone())
                .collect::<BTreeSet<_>>();
            owners.retain(|_, owner| *owner != realm);
            names
        };
        self.scoped.borrow_mut().retain(|(owner, _), _| *owner != realm);
        if names.is_empty() {
            return;
        }
        self.sources.borrow_mut().retain(|name, _| !names.contains(name));
        self.provided.borrow_mut().retain(|name, _| !names.contains(name));
        self.aliases
            .borrow_mut()
            .retain(|(referrer, _), _| !names.contains(referrer));
    }

    /// How many modules are held for realm `realm`; a test reads it to see a release happen.
    pub fn owned_by(&self, realm: usize) -> usize {
        self.owners.borrow().values().filter(|owner| **owner == realm).count()
            + self.scoped.borrow().keys().filter(|(owner, _)| *owner == realm).count()
    }

    /// The module `specifier` stands for, when a caller resolved it itself.
    pub fn aliased(&self, referrer: &str, specifier: &str) -> Option<String> {
        self.aliases
            .borrow()
            .get(&(referrer.to_owned(), specifier.to_owned()))
            .cloned()
    }

    /// Whether `name` was handed over rather than found on disk or in the engine.
    fn is_provided(&self, name: &str) -> bool {
        self.provided.borrow().contains_key(name)
    }

    /// The exports provided for `name`, if any.
    fn provided(&self, name: &str) -> Option<Vec<(String, Value)>> {
        self.provided.borrow().get(name).cloned()
    }

    /// The module the program started at, which is what `import.meta.main` compares against.
    ///
    /// Set once per realm, before anything is evaluated: a module compiled while the entry was
    /// still unknown would answer false for the rest of its life, and it is compiled once.
    pub fn set_main(&self, name: &str) {
        self.context.borrow_mut().main = Some(name.to_owned());
    }

    /// The environment `import.meta.env` answers from.
    pub fn set_env(&self, vars: Vec<(String, String)>) {
        self.context.borrow_mut().env = Some(vars.into_iter().collect());
    }

    /// Install a module: compilation happens here, and only happens once.
    pub fn load(&self, specifier: &str, path: &str, source: &str) -> Result<Rc<Module>, String> {
        let kind = kind_of(path);
        // JSON is a module whose only export is the value.
        let code = if path.ends_with(".json") {
            format!("export default {};", source.trim_start_matches('\u{feff}'))
        } else {
            compile(path, source, &self.context.borrow())?
        };
        // A CommonJS file gets its shell: require, module, exports, __filename and __dirname.
        let code = crate::cjs::wrap(
            path,
            &code,
            &|name| self.is_native(name) || self.get(name).is_some(),
            // A require the requiring package declares it can live without is not linked, so its
            // failure is the call's to catch rather than the whole graph's.
            &|specifier| crate::deps::declared_optional(path, specifier),
            self.context.borrow().main.as_deref() == Some(path),
        )
        .unwrap_or(code);
        let compiled = kind != Kind::Js;
        let module = Rc::new(Module {
            specifier: specifier.to_owned(),
            path: path.to_owned(),
            kind,
            code,
            compiled,
        });
        self.sources
            .borrow_mut()
            .insert(specifier.to_owned(), Rc::clone(&module));
        Ok(module)
    }

    /// Whether `source` compiles, compiled the way {@link load} would compile it, and installed
    /// nowhere.
    ///
    /// A caller with one reading of a snippet and a second one to try wants the answer rather than
    /// an exception, and wants it without a module: nothing lands in the table, so the same probe
    /// can be made as often as the caller likes.
    pub fn check(&self, path: &str, source: &str) -> Result<(), String> {
        // JSON is a module whose only export is the value, so the compile is of that shorter source
        // -- the same one `load` makes of it, which is what the answer has to be about.
        let code = if path.ends_with(".json") {
            format!("export default {};", source.trim_start_matches('\u{feff}'))
        } else {
            source.to_owned()
        };
        crate::compile::check(path, &code)
    }

    /// The module at `path`, read from disk the first time and from the table after that.
    ///
    /// One realm reads and compiles its own copy: the code sits in that realm's heap, and a table is
    /// not something to hand across threads.
    pub fn load_file(&self, path: &str) -> Result<Rc<Module>, String> {
        if let Some(module) = self.get(path) {
            return Ok(module);
        }
        // A URL is fetched rather than read, and what came back decides how it is compiled: a wasm
        // body is a module of a different kind, and the media type is the only honest signal. The
        // URL's own last dot says nothing -- unpkg serves .ts as text/plain.
        if crate::resolve::is_remote(path) {
            let fetched = crate::remote::body(path)?;
            // A wasm body is not a module of this kind: `WebAssembly.instantiateStreaming` is what
            // takes one, and it reads a fetch response rather than an import. Saying so beats
            // handing the bytes to the JS compiler and reporting its confusion.
            if fetched.media_type == "application/wasm" {
                return Err(format!(
                    "{path}: this is a wasm module; load it with WebAssembly.instantiateStreaming"
                ));
            }
            let source = String::from_utf8(fetched.bytes)
                .map_err(|_| format!("{path}: the body is not UTF-8"))?;
            return self.load(path, path, &source);
        }
        let disk_path = if std::path::Path::new(path).is_file() {
            path
        } else {
            crate::resolve::split_suffix(path).0
        };
        let source =
            std::fs::read_to_string(disk_path).map_err(|error| format!("{path}: {error}"))?;
        self.load(path, disk_path, &source)
    }

    pub fn get(&self, specifier: &str) -> Option<Rc<Module>> {
        self.sources.borrow().get(specifier).cloned()
    }

    pub fn all(&self) -> Vec<Rc<Module>> {
        self.sources.borrow().values().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.sources.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.sources.borrow().is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.sources
            .borrow()
            .values()
            .map(|module| module.code.len())
            .sum()
    }
}

/// The realm's module loader: a name in, a compiled source out.
///
/// The engine asks about a name twice: once to normalize a specifier against the module that wrote
/// it, once to get the source. Resolution is `crate::resolve`; the reading and the compiling happen
/// here, once per module per realm.
///
/// A name already in the table answers before resolution is tried at all, which is what lets a
/// native module or a test install a source under a plain name and import it as that name.
pub struct Loader {
    modules: Modules,
    /// Packages an import already asked the package manager for. One realm asks once: a second
    /// request for the same name would only fail the same way.
    asked: std::collections::HashSet<String>,
}

impl Loader {
    pub fn new(modules: Modules) -> Self {
        Loader {
            modules,
            asked: std::collections::HashSet::new(),
        }
    }
}

impl ModuleLoader for Loader {
    fn normalize(
        &mut self,
        scope: &mut ModuleScope<'_>,
        referrer: &str,
        specifier: &str,
        _attributes: &ModuleImportAttributes,
    ) -> Result<String, Value> {
        // A specifier somebody resolved already answers from that decision first: it may name a
        // file, or a module this runtime ships, and either way the caller's answer is the one meant.
        if let Some(name) = self.modules.aliased(referrer, specifier) {
            return Ok(name);
        }
        // Inside a realm, a name that realm provided means its own values, whatever any other
        // realm provided under the same name.
        if let Some(realm) = self.modules.owner(referrer)
            && let Some(name) = self.modules.scoped(realm, specifier)
        {
            return Ok(name);
        }
        if self.modules.is_native(specifier)
            || self.modules.is_provided(specifier)
            || self.modules.get(specifier).is_some()
        {
            return Ok(specifier.to_owned());
        }
        match crate::resolve::resolve(referrer, specifier) {
            Ok(path) => Ok(path),
            // Nothing on disk. If the specifier names a package, the import is a request for it:
            // install it and resolve again. Anything else keeps the first reason, which says where
            // the file was looked for.
            Err(reason) => {
                let package = crate::deps::package_of(specifier);
                let wanted = package
                    .as_ref()
                    .map(|package| self.asked.insert(package.clone()))
                    .unwrap_or(false);
                if !wanted {
                    return Err(native(scope, &reason));
                }
                match crate::deps::fetch(specifier, referrer) {
                    crate::deps::Outcome::Installed => match crate::resolve::resolve(referrer, specifier)
                    {
                        Ok(path) => Ok(path),
                        Err(reason) => Err(native(scope, &reason)),
                    },
                    crate::deps::Outcome::NotAPackage => Err(native(scope, &reason)),
                    crate::deps::Outcome::Failed(why) => {
                        Err(native(scope, &format!("{why}\n(the import was '{specifier}' from {referrer}, and {reason})")))
                    }
                }
            }
        }
    }

    fn load(
        &mut self,
        scope: &mut ModuleScope<'_>,
        name: &str,
        _attributes: &ModuleImportAttributes,
    ) -> Result<ModuleSource, Value> {
        // Values, not source: handed over as they stand, so nothing is read or compiled.
        if let Some(exports) = self.modules.provided(name) {
            return Ok(ModuleSource::Synthetic { exports });
        }
        match self.modules.load_file(name) {
            Ok(module) => Ok(ModuleSource::source(module.code.clone().into_bytes())),
            Err(reason) => Err(native(scope, &reason)),
        }
    }
}

/// The error a failed import reports: a TypeError, its message the reason resolution or reading gave.
fn native(scope: &mut ModuleScope<'_>, reason: &str) -> Value {
    scope
        .new_native_error(NativeErrorKind::Type, reason)
        .unwrap_or(Value::Undefined)
}
