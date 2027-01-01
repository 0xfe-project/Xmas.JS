//! A bare specifier that is not installed yet.
//!
//! `import` goes through crate::resolve, which only looks at what is already on disk. When nothing is
//! there, the import is asking for a package nobody installed: this decides which package that is,
//! where its node_modules belongs, and asks the package manager for it. The loader then resolves one
//! more time, and the whole thing costs a download once and a directory lookup afterwards.
//!
//! The package manager is in this process already (the CLI is both halves), so nothing has to be
//! spawned and nothing leaves the machine except the registry request. See docs/modules.md.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// What asking the package manager for a missing specifier came to.
pub enum Outcome {
    /// It is on disk now; resolve the specifier again.
    Installed,
    /// This specifier does not name a package, so there is nothing to install.
    NotAPackage,
    /// It named a package and installing it failed, for the reason inside.
    Failed(String),
}

/// Install what `specifier`, imported by `referrer`, names.
pub fn fetch(specifier: &str, referrer: &str) -> Outcome {
    let package = match package_of(specifier) {
        Some(package) => package,
        None => return Outcome::NotAPackage,
    };
    // A compiled program carries what it imports; it never downloads a package where it runs.
    if crate::vfs::contains(referrer) {
        return Outcome::Failed(format!(
            "'{package}' is not in the compiled program (bundle it, or carry it with --packages deps)"
        ));
    }
    let root = match project_root(referrer) {
        Some(root) => root,
        None => {
            return Outcome::Failed(format!(
                "installing '{package}' would need a package.json above {referrer}, and there is none"
            ));
        }
    };
    // An import that downloads something is worth one line: it explains a pause and a network call
    // the program did not mention anywhere.
    eprintln!("xmas: installing {package} for '{specifier}'");
    match crate::package::autoload::install_package(&root, &package) {
        Ok(()) => Outcome::Installed,
        Err(error) => Outcome::Failed(format!("{error:#}")),
    }
}

/// The package a bare specifier names: `ms` and `ms/index.js` are `ms`, `@scope/pkg/x` is
/// `@scope/pkg`.
pub fn package_of(specifier: &str) -> Option<String> {
    if specifier.is_empty()
        || specifier.starts_with('.')
        || specifier.starts_with('/')
        || specifier.starts_with("node:")
        || specifier.starts_with('#')
        || specifier.contains(':')
    {
        return None;
    }
    let mut parts = specifier.split('/');
    let first = parts.next()?;
    if first.starts_with('@') {
        let second = parts.next()?;
        Some(format!("{first}/{second}"))
    } else {
        Some(first.to_owned())
    }
}

/// The nearest directory at or above the importer that has a package.json: where node_modules is.
pub fn project_root(referrer: &str) -> Option<PathBuf> {
    let mut directory = Path::new(referrer).parent()?;
    loop {
        if crate::vfs::is_file(directory.join("package.json")) {
            return Some(directory.to_path_buf());
        }
        directory = directory.parent()?;
    }
}

/// Whether the package that wrote `require(specifier)` declares it optional.
///
/// Two declarations mean the same thing to Node, and both say "this may not be here": an entry in
/// `optionalDependencies` (nice to have, a platform's native addon usually) and a peer with
/// `optional: true` (the caller may bring one). Neither is installed on the import's behalf: the
/// require that asks for it fails on the spot, which a `try/catch` takes -- that is how a library
/// reaches for an addon it works without.
pub fn declared_optional(referrer: &str, specifier: &str) -> bool {
    let Some(package) = package_of(specifier) else {
        return false;
    };
    let Some(root) = project_root(referrer) else {
        return false;
    };
    optional_in(&root).contains(&package)
}

/// The packages `directory`'s package.json declares optional.
///
/// Cached per directory: a program requires thousands of files from the same package, and what a
/// package.json says cannot change while it runs.
fn optional_in(directory: &Path) -> Arc<HashSet<String>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<HashSet<String>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(set) = cache.lock().unwrap().get(directory) {
        return Arc::clone(set);
    }
    let set = Arc::new(read_optional(directory));
    cache
        .lock()
        .unwrap()
        .insert(directory.to_path_buf(), Arc::clone(&set));
    set
}

fn read_optional(directory: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(text) = crate::vfs::fs_read_to_string(directory.join("package.json")) else {
        return set;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
        return set;
    };
    if let Some(map) = json
        .get("optionalDependencies")
        .and_then(|value| value.as_object())
    {
        set.extend(map.keys().cloned());
    }
    if let Some(meta) = json
        .get("peerDependenciesMeta")
        .and_then(|value| value.as_object())
    {
        for (name, entry) in meta {
            if entry.get("optional").and_then(|value| value.as_bool()) == Some(true) {
                set.insert(name.clone());
            }
        }
    }
    set
}
