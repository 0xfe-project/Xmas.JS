//! Hot Module Replacement (HMR) runtime, single-pass `tsrs` export-slot instrumentation,
//! reverse dependency graph propagation, and fallback to clean restart.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tachyon::engine::api::core::Value;
use tsrs_ast::{Kind, Node, SourceFileParseOptions};
use tsrs_core::{P, ScriptKind};

use crate::driver::Driver;
use crate::entry::{evaluate_file, realm};
use crate::host::Host;
use crate::package::watch::watch;

/// JS runtime installed on `globalThis.__xmas_hmr` only when `--hmr` is active.
pub const HMR_PRELUDE: &str = r#"
(() => {
  const modules = new Map();
  const state = (id) => {
    let entry = modules.get(id);
    if (!entry) {
      entry = {
        data: {},
        acceptSelf: false,
        acceptSelfCbs: [],
        acceptDeps: new Map(),
        disposeCbs: [],
        updaters: [],
      };
      modules.set(id, entry);
    }
    return entry;
  };

  function toPath(resolved) {
    if (typeof resolved !== 'string') return '';
    if (resolved.startsWith('file://')) {
      try {
        return decodeURIComponent(new URL(resolved).pathname);
      } catch {
        return resolved.slice(7);
      }
    }
    return resolved;
  }

  globalThis.__xmas_hmr = {
    createHot(id, resolveFn) {
      const entry = state(id);
      return {
        get data() {
          return entry.data;
        },
        accept(depOrCb, cb) {
          if (depOrCb === undefined) {
            entry.acceptSelf = true;
            return;
          }
          if (typeof depOrCb === 'function') {
            entry.acceptSelf = true;
            entry.acceptSelfCbs.push(depOrCb);
            return;
          }
          if (typeof depOrCb === 'string') {
            const depPath = toPath(resolveFn(depOrCb));
            let list = entry.acceptDeps.get(depPath);
            if (!list) {
              list = [];
              entry.acceptDeps.set(depPath, list);
            }
            if (typeof cb === 'function') list.push(cb);
            return;
          }
          if (Array.isArray(depOrCb)) {
            const depPaths = depOrCb.map((d) => toPath(resolveFn(d)));
            for (const depPath of depPaths) {
              let list = entry.acceptDeps.get(depPath);
              if (!list) {
                list = [];
                entry.acceptDeps.set(depPath, list);
              }
              if (typeof cb === 'function') {
                list.push((mod) => cb(depPaths.map((p) => (p === depPath ? mod : undefined))));
              }
            }
          }
        },
        dispose(cb) {
          if (typeof cb === 'function') {
            entry.disposeCbs.push(cb);
          }
        },
      };
    },
    register(id, updater) {
      const entry = state(id);
      if (entry.updaters.length === 0) {
        entry.updaters.push(updater);
      }
    },
    canAcceptSelf(id) {
      const entry = modules.get(id);
      return Boolean(entry && entry.acceptSelf);
    },
    canAcceptDep(importerId, depId) {
      const entry = modules.get(importerId);
      return Boolean(entry && entry.acceptDeps.has(depId));
    },
    runDispose(id) {
      const entry = modules.get(id);
      if (!entry) return;
      const cbs = entry.disposeCbs.splice(0);
      for (const cb of cbs) {
        cb(entry.data);
      }
      entry.acceptSelf = false;
      entry.acceptSelfCbs = [];
      entry.acceptDeps.clear();
    },
    applyUpdate(id, nextNs) {
      const entry = modules.get(id);
      if (!entry) return;
      for (const updater of entry.updaters) {
        updater(nextNs);
      }
      for (const cb of entry.acceptSelfCbs) {
        cb(nextNs);
      }
    },
    notifyDepAccepted(importerId, depId, nextNs) {
      const entry = modules.get(importerId);
      if (!entry) return;
      const cbs = entry.acceptDeps.get(depId);
      if (!cbs) return;
      for (const cb of cbs) {
        cb(nextNs);
      }
    },
  };
})();
"#;

/// A single text replacement in UTF-8 byte offsets.
#[derive(Debug, Clone)]
struct Edit {
    start: usize,
    end: usize,
    replacement: String,
}

/// Rewrite top-level exported declarations into mutable live-binding `let` slots in a single
/// `tsrs_parser` pass and append `globalThis.__xmas_hmr?.register(...)` so importers see
/// updated exports in place through Tachyon's native live-binding cells.
pub fn instrument_exports(canonical_path: &str, code: &str) -> String {
    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: "/hmr.js".into(),
            ..Default::default()
        },
        code,
        ScriptKind::JS,
    );
    if file.diagnostics().iter().any(|d| d.code() != 1108) {
        return code.to_owned();
    }

    let mut edits: Vec<Edit> = Vec::new();
    // (exported_name, local_binding_name)
    let mut slots: Vec<(String, String)> = Vec::new();
    // Local top-level `const` declaration keyword spans by identifier name, in case `export { x }`
    // exports a previously declared `const`.
    let mut const_decls: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut exported_locals: BTreeSet<String> = BTreeSet::new();

    for &stmt in file.statements.nodes().iter() {
        match stmt.kind() {
            Kind::VariableStatement => {
                let vs = stmt.as_variable_statement();
                let is_export = has_export_modifier(stmt);
                let decl_list = vs.declaration_list.as_variable_declaration_list();
                let list_start = skip_trivia(
                    code,
                    vs.declaration_list
                        .pos()
                        .source_offset()
                        .unwrap_or_default() as usize,
                );
                let is_const = code[list_start..].starts_with("const")
                    && !code
                        .as_bytes()
                        .get(list_start + 5)
                        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'$');

                let mut names = Vec::new();
                for decl in decl_list.declarations.nodes().iter() {
                    let vd = decl.as_variable_declaration();
                    collect_binding_names(vd.name, &mut names);
                }

                if is_export {
                    if is_const {
                        edits.push(Edit {
                            start: list_start,
                            end: list_start + 5,
                            replacement: "let".to_owned(),
                        });
                    }
                    for name in names {
                        slots.push((name.clone(), name));
                    }
                } else if is_const {
                    for name in names {
                        const_decls.insert(name, (list_start, list_start + 5));
                    }
                }
            }
            Kind::FunctionDeclaration => {
                if !has_export_modifier(stmt) {
                    continue;
                }
                let fd = stmt.as_function_declaration();
                let is_default = has_default_modifier(stmt);
                let stmt_start = skip_trivia(
                    code,
                    stmt.pos().source_offset().unwrap_or_default() as usize,
                );
                let stmt_end = stmt.end().source_offset().unwrap_or_default() as usize;
                let fn_text = strip_export_default_prefix(&code[stmt_start..stmt_end]);

                if is_default {
                    let local = fd
                        .name()
                        .map(|n| n.as_identifier().text().to_owned())
                        .unwrap_or_else(|| "__xmas_hmr_default".to_owned());
                    let replacement =
                        format!("let {local} = {fn_text}; export {{ {local} as default }};");
                    edits.push(Edit {
                        start: stmt_start,
                        end: stmt_end,
                        replacement,
                    });
                    slots.push(("default".to_owned(), local));
                } else if let Some(name_node) = fd.name() {
                    let name = name_node.as_identifier().text().to_owned();
                    let replacement = format!("let {name} = {fn_text}; export {{ {name} }};");
                    edits.push(Edit {
                        start: stmt_start,
                        end: stmt_end,
                        replacement,
                    });
                    slots.push((name.clone(), name));
                }
            }
            Kind::ClassDeclaration => {
                if !has_export_modifier(stmt) {
                    continue;
                }
                let cd = stmt.as_class_declaration();
                let is_default = has_default_modifier(stmt);
                let stmt_start = skip_trivia(
                    code,
                    stmt.pos().source_offset().unwrap_or_default() as usize,
                );
                let stmt_end = stmt.end().source_offset().unwrap_or_default() as usize;
                let cls_text = strip_export_default_prefix(&code[stmt_start..stmt_end]);

                if is_default {
                    let local = cd
                        .name()
                        .map(|n| n.as_identifier().text().to_owned())
                        .unwrap_or_else(|| "__xmas_hmr_default".to_owned());
                    let replacement =
                        format!("let {local} = {cls_text}; export {{ {local} as default }};");
                    edits.push(Edit {
                        start: stmt_start,
                        end: stmt_end,
                        replacement,
                    });
                    slots.push(("default".to_owned(), local));
                } else if let Some(name_node) = cd.name() {
                    let name = name_node.as_identifier().text().to_owned();
                    let replacement = format!("let {name} = {cls_text}; export {{ {name} }};");
                    edits.push(Edit {
                        start: stmt_start,
                        end: stmt_end,
                        replacement,
                    });
                    slots.push((name.clone(), name));
                }
            }
            Kind::ExportAssignment => {
                let ea = stmt.as_export_assignment();
                if ea.is_export_equals {
                    continue;
                }
                let stmt_start = skip_trivia(
                    code,
                    stmt.pos().source_offset().unwrap_or_default() as usize,
                );
                let stmt_end = stmt.end().source_offset().unwrap_or_default() as usize;
                let expr_start = skip_trivia(
                    code,
                    ea.expression().pos().source_offset().unwrap_or_default() as usize,
                );
                let expr_end = ea.expression().end().source_offset().unwrap_or_default() as usize;
                let expr_text = code[expr_start..expr_end].trim_end_matches(';');
                let replacement = format!(
                    "let __xmas_hmr_default = ({expr_text}); export {{ __xmas_hmr_default as default }};"
                );
                edits.push(Edit {
                    start: stmt_start,
                    end: stmt_end,
                    replacement,
                });
                slots.push(("default".to_owned(), "__xmas_hmr_default".to_owned()));
            }
            Kind::ExportDeclaration => {
                let ed = stmt.as_export_declaration();
                if ed.module_specifier.is_some() {
                    continue;
                }
                if let Some(clause) = ed.export_clause
                    && clause.kind() == Kind::NamedExports
                {
                    let named = clause.as_named_exports();
                    for spec in named.elements.nodes().iter() {
                        let es = spec.as_export_specifier();
                        let exported = es.name.as_identifier().text().to_owned();
                        let local = es
                            .property_name
                            .map(|n| n.as_identifier().text().to_owned())
                            .unwrap_or_else(|| exported.clone());
                        exported_locals.insert(local.clone());
                        slots.push((exported, local));
                    }
                }
            }
            _ => {}
        }
    }

    // Turn local `const` declarations referenced by `export { x }` into `let` so they can be
    // reassigned in-place during HMR.
    let mut upgraded_spans: BTreeSet<(usize, usize)> = BTreeSet::new();
    for local in &exported_locals {
        if let Some(&span) = const_decls.get(local)
            && upgraded_spans.insert(span)
        {
            edits.push(Edit {
                start: span.0,
                end: span.1,
                replacement: "let".to_owned(),
            });
        }
    }

    // Apply edits from back to front so byte offsets stay valid.
    edits.sort_by_key(|a| std::cmp::Reverse(a.start));
    let mut out = code.to_owned();
    for edit in edits {
        if edit.start <= edit.end && edit.end <= out.len() {
            out.replace_range(edit.start..edit.end, &edit.replacement);
        }
    }

    // Inject import.meta.hot at the top (after any leading comments/shebang) and register
    // the live export-slot updater at the bottom.
    let id_json = serde_json::to_string(canonical_path).unwrap_or_else(|_| "\"\"".to_owned());
    let header = format!(
        "if (globalThis.__xmas_hmr && import.meta.hot === undefined) {{ Object.defineProperty(import.meta, \"hot\", {{ value: globalThis.__xmas_hmr.createHot({id_json}, import.meta.resolve), configurable: true, enumerable: true }}); }}\n"
    );
    out.insert_str(0, &header);
    out.push_str(
        "
;globalThis.__xmas_hmr?.register(",
    );
    out.push_str(&id_json);
    out.push_str(
        ", (__next) => {
",
    );
    for (exported, local) in &slots {
        let key_json = serde_json::to_string(exported).unwrap_or_else(|_| "\"\"".to_owned());
        out.push_str(&format!(
            "  if ({key_json} in __next) {local} = __next[{key_json}];
"
        ));
    }
    out.push_str(
        "});
",
    );
    out
}

fn has_export_modifier(node: P<Node>) -> bool {
    node.modifiers()
        .map(|mods| mods.nodes().iter().any(|m| m.kind() == Kind::ExportKeyword))
        .unwrap_or(false)
}

fn has_default_modifier(node: P<Node>) -> bool {
    node.modifiers()
        .map(|mods| {
            mods.nodes()
                .iter()
                .any(|m| m.kind() == Kind::DefaultKeyword)
        })
        .unwrap_or(false)
}

fn collect_binding_names(node: P<Node>, out: &mut Vec<String>) {
    match node.kind() {
        Kind::Identifier => {
            out.push(node.as_identifier().text().to_owned());
        }
        Kind::ObjectBindingPattern | Kind::ArrayBindingPattern => {
            node.for_each_child(&mut |child| {
                if child.kind() == Kind::BindingElement
                    && let Some(name) = child.as_binding_element().name
                {
                    collect_binding_names(name, out);
                }
                false
            });
        }
        _ => {}
    }
}

fn skip_trivia(code: &str, mut offset: usize) -> usize {
    let bytes = code.as_bytes();
    while offset < bytes.len() {
        let b = bytes[offset];
        if b.is_ascii_whitespace() {
            offset += 1;
            continue;
        }
        if b == b'/' && bytes.get(offset + 1) == Some(&b'/') {
            offset += 2;
            while offset < bytes.len() && bytes[offset] != b'\n' {
                offset += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(offset + 1) == Some(&b'*') {
            offset += 2;
            while offset + 1 < bytes.len() && !(bytes[offset] == b'*' && bytes[offset + 1] == b'/')
            {
                offset += 1;
            }
            offset = (offset + 2).min(bytes.len());
            continue;
        }
        break;
    }
    offset
}

fn strip_export_default_prefix(s: &str) -> &str {
    let s = s.trim_start();
    let s = s.strip_prefix("export").unwrap_or(s).trim_start();
    let s = s.strip_prefix("default").unwrap_or(s).trim_start();
    s.trim_end_matches(';').trim()
}

/// Outcome of tracing the reverse dependency graph from changed files to `accept` boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HmrPlan {
    /// All paths from changed files terminate at `import.meta.hot.accept` boundaries.
    HotUpdate {
        /// Modules to dispose and re-evaluate in dependency-first order.
        modules_to_reload: Vec<String>,
        /// `(importer_id, dep_id)` edges whose `accept(dep, cb)` callbacks should be invoked.
        dep_notifications: Vec<(String, String)>,
    },
    /// At least one path reached a root/entry module without hitting an `accept` boundary.
    FullRestart {
        /// Modules that were affected and should have `dispose` invoked before restart.
        affected: Vec<String>,
    },
}

/// Plan an HMR update using the reverse dependency graph and the runtime's accept-boundary queries.
pub fn plan_update(
    changed: &[String],
    importers_of: impl Fn(&str) -> Vec<String>,
    mut can_accept_self: impl FnMut(&str) -> bool,
    mut can_accept_dep: impl FnMut(&str, &str) -> bool,
) -> HmrPlan {
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut reload_order: Vec<String> = Vec::new();
    let mut dep_notifications: Vec<(String, String)> = Vec::new();
    let mut queue: VecDeque<String> = VecDeque::new();

    for path in changed {
        if visited.insert(path.clone()) {
            queue.push_back(path.clone());
        }
    }

    let mut needs_full_restart = false;

    while let Some(curr) = queue.pop_front() {
        reload_order.push(curr.clone());

        if can_accept_self(&curr) {
            continue;
        }

        let importers = importers_of(&curr);
        if importers.is_empty() {
            needs_full_restart = true;
            continue;
        }

        for importer in importers {
            if can_accept_dep(&importer, &curr) {
                dep_notifications.push((importer, curr.clone()));
            } else if visited.insert(importer.clone()) {
                queue.push_back(importer);
            }
        }
    }

    if needs_full_restart {
        HmrPlan::FullRestart {
            affected: reload_order,
        }
    } else {
        HmrPlan::HotUpdate {
            modules_to_reload: reload_order,
            dep_notifications,
        }
    }
}

/// Run a JS/TS entry file in `--hmr` mode:
/// - Tracks module reverse dependencies and provides `import.meta.hot`.
/// - Re-parses changed modules with `tachyon-frontend` (`tsrs`) and swaps export slots in place
///   when bounded by `import.meta.hot.accept`.
/// - Falls back cleanly to a full realm restart (dropping the old realm completely) when no
///   `accept` boundary exists.
pub fn run_file_hmr(
    entry: &Path,
    preloads: &[PathBuf],
    script_args: &[String],
    watch_paths: &[PathBuf],
) -> Result<(), String> {
    let entry_canonical = crate::paths::canonicalize(entry)
        .map_err(|error| format!("{}: {error}", entry.display()))?;
    let effective_paths: Vec<PathBuf> = if watch_paths.is_empty() {
        let default_dir = entry_canonical
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        vec![default_dir]
    } else {
        watch_paths.to_vec()
    };

    let watcher =
        watch(effective_paths.iter().map(|p| p.as_ref())).map_err(|e| format!("watch: {e:#}"))?;

    let mut generation: u64 = 0;

    loop {
        let mut driver = boot_hmr_driver(&entry_canonical, preloads, script_args)?;
        let mut needs_restart = false;

        while !needs_restart {
            if let Err(err) = driver.slice() {
                eprintln!("[hmr] runtime error: {err}");
            }
            for rejection in driver.take_rejections() {
                eprintln!("[hmr] unhandled rejection: {rejection}");
            }

            if let Some(event) = watcher.next_timeout(Duration::from_millis(15)) {
                let mut changed_paths = Vec::new();
                collect_canonical_paths(&event.paths, &mut changed_paths);
                while let Some(more) = watcher.try_next() {
                    collect_canonical_paths(&more.paths, &mut changed_paths);
                }
                changed_paths.sort();
                changed_paths.dedup();

                // Filter to modules that are actually loaded in this realm.
                let loaded_changed: Vec<String> = changed_paths
                    .into_iter()
                    .filter(|p| driver.host.modules.is_loaded_canonical(p))
                    .collect();

                if loaded_changed.is_empty() {
                    continue;
                }

                let modules = driver.host.modules.clone();
                let mut self_accepts = BTreeSet::new();
                let mut dep_accepts = BTreeSet::new();
                for id in modules.loaded_canonicals() {
                    if js_bool_call(&mut driver, "canAcceptSelf", &[&id]) {
                        self_accepts.insert(id.clone());
                    }
                    for imp in modules.importers_of(&id) {
                        if js_bool_call(&mut driver, "canAcceptDep", &[&imp, &id]) {
                            dep_accepts.insert((imp, id.clone()));
                        }
                    }
                }
                let plan = plan_update(
                    &loaded_changed,
                    |id| modules.importers_of(id),
                    |id| self_accepts.contains(id),
                    |imp, dep| dep_accepts.contains(&(imp.to_owned(), dep.to_owned())),
                );

                match plan {
                    HmrPlan::HotUpdate {
                        modules_to_reload,
                        dep_notifications,
                    } => {
                        eprintln!("[hmr] hot updating {} module(s)", modules_to_reload.len());
                        for id in &modules_to_reload {
                            let _ = js_void_call(&mut driver, "runDispose", &[id]);
                        }
                        let mut failed = false;
                        let mut reloaded_vars: BTreeMap<String, String> = BTreeMap::new();
                        for id in &modules_to_reload {
                            generation += 1;
                            let versioned = format!("{id}?hmr={generation}");
                            let var_name = format!("__xmas_hmr_ns_{generation}");
                            if let Err(err) =
                                hot_reload_module(&mut driver, id, &versioned, &var_name)
                            {
                                eprintln!("[hmr] reload failed for {id}: {err}");
                                failed = true;
                                break;
                            }
                            reloaded_vars.insert(id.clone(), var_name);
                        }
                        if !failed {
                            for (importer, dep) in &dep_notifications {
                                if let Some(var_name) = reloaded_vars.get(dep) {
                                    let _ =
                                        notify_dep_accepted(&mut driver, importer, dep, var_name);
                                }
                            }
                        }
                    }
                    HmrPlan::FullRestart { affected } => {
                        eprintln!("[hmr] no accept boundary; falling back to full restart");
                        for id in &affected {
                            let _ = js_void_call(&mut driver, "runDispose", &[id]);
                        }
                        needs_restart = true;
                    }
                }
            }
        }
        // Dropping `driver` here cleanly tears down the realm, timers, sockets, and handles.
        drop(driver);
    }
}

fn boot_hmr_driver(
    entry: &Path,
    preloads: &[PathBuf],
    script_args: &[String],
) -> Result<Driver, String> {
    let host = Host::new();
    host.modules.set_hmr(true);
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "xmas".to_owned());
    let mut argv = Vec::with_capacity(1 + script_args.len());
    argv.push(exe);
    argv.extend_from_slice(script_args);
    host.env.set_args(argv);

    let mut driver = realm(host, "")?;
    driver.eval(HMR_PRELUDE)?;

    for preload in preloads {
        let preload_path = crate::paths::canonicalize(preload)
            .map_err(|error| format!("--preload {}: {error}", preload.display()))?;
        evaluate_file(&mut driver, &preload_path)?;
    }
    if let Err(err) = evaluate_file(&mut driver, entry) {
        eprintln!("[hmr] entry error: {err}");
    }
    Ok(driver)
}

fn collect_canonical_paths(paths: &[PathBuf], out: &mut Vec<String>) {
    for p in paths {
        let canonical = crate::paths::canonicalize(p).unwrap_or_else(|_| p.clone());
        out.push(crate::paths::specifier(&canonical));
    }
}

fn js_bool_call(driver: &mut Driver, method: &str, args: &[&str]) -> bool {
    let args_json: Vec<String> = args
        .iter()
        .map(|a| serde_json::to_string(a).unwrap_or_else(|_| "\"\"".to_owned()))
        .collect();
    let script = format!(
        "Boolean(globalThis.__xmas_hmr?.{method}({}))",
        args_json.join(", ")
    );
    match driver.eval(&script) {
        Ok(Value::Bool(b)) => b,
        _ => false,
    }
}

fn js_void_call(driver: &mut Driver, method: &str, args: &[&str]) -> Result<(), String> {
    let args_json: Vec<String> = args
        .iter()
        .map(|a| serde_json::to_string(a).unwrap_or_else(|_| "\"\"".to_owned()))
        .collect();
    let script = format!("globalThis.__xmas_hmr?.{method}({});", args_json.join(", "));
    driver.eval(&script).map(|_| ())
}

fn hot_reload_module(
    driver: &mut Driver,
    canonical_id: &str,
    versioned_specifier: &str,
    var_name: &str,
) -> Result<(), String> {
    let id_json = serde_json::to_string(canonical_id).unwrap_or_else(|_| "\"\"".to_owned());
    let spec_json =
        serde_json::to_string(versioned_specifier).unwrap_or_else(|_| "\"\"".to_owned());
    let script = format!(
        "import({spec_json}).then((ns) => {{ globalThis.{var_name} = ns; globalThis.__xmas_hmr?.applyUpdate({id_json}, ns); }}).catch((e) => {{ globalThis.__xmas_hmr_err = String(e); }});"
    );
    driver.eval("globalThis.__xmas_hmr_err = null;")?;
    driver.eval(&script)?;
    // Pump microtasks until the dynamic import settles.
    for _ in 0..200 {
        let slice = driver.slice()?;
        let pending = driver
            .runtime()
            .is_job_pending()
            .map_err(|e| format!("{e}"))?;
        if !pending && slice.jobs == 0 && slice.settled == 0 {
            break;
        }
    }
    if let Ok(Value::String(err_str)) = driver.eval("globalThis.__xmas_hmr_err") {
        let msg = err_str.to_string();
        if !msg.is_empty() {
            return Err(msg);
        }
    }
    Ok(())
}

fn notify_dep_accepted(
    driver: &mut Driver,
    importer_id: &str,
    dep_id: &str,
    var_name: &str,
) -> Result<(), String> {
    let imp_json = serde_json::to_string(importer_id).unwrap_or_else(|_| "\"\"".to_owned());
    let dep_json = serde_json::to_string(dep_id).unwrap_or_else(|_| "\"\"".to_owned());
    let script = format!(
        "globalThis.__xmas_hmr?.notifyDepAccepted({imp_json}, {dep_json}, globalThis.{var_name}); delete globalThis.{var_name};"
    );
    driver.eval(&script).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instrument_exports_rewrites_const_function_and_default() {
        let src = r#"
export const count = 1;
export function greet(name) { return "hi " + name; }
export default 42;
"#;
        let out = instrument_exports("/app/mod.ts", src);
        assert!(out.contains("export let count = 1;"), "out: {out}");
        assert!(out.contains("let greet = function greet"), "out: {out}");
        assert!(out.contains("let __xmas_hmr_default = (42);"), "out: {out}");
        assert!(
            out.contains("globalThis.__xmas_hmr?.register(\"/app/mod.ts\""),
            "out: {out}"
        );
        assert!(
            out.contains("if (\"count\" in __next) count = __next[\"count\"];"),
            "out: {out}"
        );
        assert!(
            out.contains("if (\"greet\" in __next) greet = __next[\"greet\"];"),
            "out: {out}"
        );
        assert!(
            out.contains("if (\"default\" in __next) __xmas_hmr_default = __next[\"default\"];"),
            "out: {out}"
        );
    }

    #[test]
    fn plan_update_stops_at_self_accept_boundary() {
        let plan = plan_update(
            &["/app/leaf.ts".to_owned()],
            |id| match id {
                "/app/leaf.ts" => vec!["/app/entry.ts".to_owned()],
                _ => vec![],
            },
            |id| id == "/app/leaf.ts",
            |_, _| false,
        );
        assert_eq!(
            plan,
            HmrPlan::HotUpdate {
                modules_to_reload: vec!["/app/leaf.ts".to_owned()],
                dep_notifications: vec![],
            }
        );
    }

    #[test]
    fn plan_update_propagates_to_dep_accept_boundary() {
        let plan = plan_update(
            &["/app/leaf.ts".to_owned()],
            |id| match id {
                "/app/leaf.ts" => vec!["/app/mid.ts".to_owned()],
                "/app/mid.ts" => vec!["/app/entry.ts".to_owned()],
                _ => vec![],
            },
            |_| false,
            |imp, dep| imp == "/app/entry.ts" && dep == "/app/mid.ts",
        );
        assert_eq!(
            plan,
            HmrPlan::HotUpdate {
                modules_to_reload: vec!["/app/leaf.ts".to_owned(), "/app/mid.ts".to_owned()],
                dep_notifications: vec![("/app/entry.ts".to_owned(), "/app/mid.ts".to_owned())],
            }
        );
    }

    #[test]
    fn plan_update_falls_back_to_full_restart_without_accept_boundary() {
        let plan = plan_update(
            &["/app/leaf.ts".to_owned()],
            |id| match id {
                "/app/leaf.ts" => vec!["/app/entry.ts".to_owned()],
                _ => vec![],
            },
            |_| false,
            |_, _| false,
        );
        assert_eq!(
            plan,
            HmrPlan::FullRestart {
                affected: vec!["/app/leaf.ts".to_owned(), "/app/entry.ts".to_owned()],
            }
        );
    }
}
