//! Environment variables, working directory, and startup arguments.
//!
//! It takes a snapshot of the process environment: the values read on the JS side do not change during a single run,
//! and tests can also inject a fake one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

struct Inner {
    vars: BTreeMap<String, String>,
    cwd: PathBuf,
    args: Vec<String>,
}

#[derive(Clone)]
pub struct Env(Rc<RefCell<Inner>>);

impl Env {
    pub fn snapshot() -> Self {
        Env(Rc::new(RefCell::new(Inner {
            vars: std::env::vars().collect(),
            cwd: std::env::current_dir().unwrap_or_default(),
            args: std::env::args().collect(),
        })))
    }

    pub fn empty() -> Self {
        Env(Rc::new(RefCell::new(Inner {
            vars: BTreeMap::new(),
            cwd: std::env::current_dir().unwrap_or_default(),
            args: Vec::new(),
        })))
    }

    fn resolve_key(&self, key: &str) -> Option<String> {
        let inner = self.0.borrow();
        if inner.vars.contains_key(key) {
            return Some(key.to_owned());
        }
        #[cfg(windows)]
        {
            if let Some(found) = inner.vars.keys().find(|k| k.eq_ignore_ascii_case(key)) {
                return Some(found.clone());
            }
        }
        None
    }

    pub fn get(&self, key: &str) -> Option<String> {
        let inner = self.0.borrow();
        if let Some(value) = inner.vars.get(key) {
            return Some(value.clone());
        }
        #[cfg(windows)]
        {
            if let Some((_, value)) = inner.vars.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                return Some(value.clone());
            }
        }
        None
    }

    pub fn set(&self, key: &str, value: &str) {
        let actual = self.resolve_key(key).unwrap_or_else(|| key.to_owned());
        self.0
            .borrow_mut()
            .vars
            .insert(actual, value.to_owned());
    }

    pub fn remove(&self, key: &str) -> Option<String> {
        let actual = self.resolve_key(key)?;
        self.0.borrow_mut().vars.remove(&actual)
    }

    pub fn len(&self) -> usize {
        self.0.borrow().vars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().vars.is_empty()
    }

    pub fn all(&self) -> Vec<(String, String)> {
        self.0
            .borrow()
            .vars
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    pub fn cwd(&self) -> PathBuf {
        self.0.borrow().cwd.clone()
    }

    pub fn set_cwd(&self, cwd: PathBuf) {
        self.0.borrow_mut().cwd = cwd;
    }

    pub fn args(&self) -> Vec<String> {
        self.0.borrow().args.clone()
    }

    pub fn set_args(&self, args: Vec<String>) {
        self.0.borrow_mut().args = args;
    }
}
