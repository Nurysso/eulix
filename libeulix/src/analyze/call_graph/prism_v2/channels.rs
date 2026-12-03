// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

//! Inferred "async" edges across Go channels.
//!
//! A syntax call graph has no edge from `tryRequest`, which does
//! `pq.queue <- msg`, to `requestWorker`, which does `for msg := range
//! pq.queue` in a goroutine. Agents asking how a request is processed lose
//! the chain exactly there. This pass links every function that sends on a
//! field channel to the functions in the same package that receive from the
//! same field of the same type: `Sub.events` (a slice) is not `Pub.events`
//! (a channel), even when the two types live in one package. The edge is
//! labelled "async" so readers can tell it was inferred, not resolved.

use std::collections::{BTreeSet, HashMap};

use crate::struc::kb_struct::{Attribute, ChanOp, FileData, Function};

use super::{RawEdge, EDGE_ASYNC};

/// A field name with more receivers than this in one package (`done`,
/// `stop`, `ch` shared by many select loops) links too much to be useful.
pub(super) const MAX_RECEIVERS: usize = 4;

/// The owner of one channel operation: its package directory, the name of
/// the type that declares the field, and the field itself.
type ChanKey<'a> = (u32, &'a str, &'a str);

/// The type that owns the selector of `op`, as the function declares it:
/// the method's own receiver (`s` in `func (s *Sub) drain()`), else a typed
/// parameter or local (`pq` in `func drain(pq *Queue)`), else a typed
/// package variable anywhere in the package (`pkg_vars`). An owner the
/// function does not declare makes no edge: a name-only match would link
/// unrelated fields.
fn owner_type<'f>(
    f: &'f Function,
    dir: u32,
    op: &ChanOp,
    pkg_vars: &HashMap<(u32, &'f str), &'f str>,
) -> Option<&'f str> {
    let go = f.lang_info.go.as_deref()?;
    let root = op.root.as_str();
    if go.receiver_name.as_deref() == Some(root) {
        return go.receiver_type.as_deref().and_then(bare_type);
    }
    if let Some(v) = f.variables.iter().find(|v| v.name == root) {
        return v.var_type.as_deref().and_then(bare_type);
    }
    pkg_vars.get(&(dir, root)).and_then(|t| bare_type(t))
}

/// `*Queue` and `Queue[T]` become `Queue`, the name a struct is declared
/// under. Anything else (a qualified `config.Queue`, a pointer, …) stays as
/// recorded and meets no struct by that name. Empty when the text is empty.
fn bare_type(text: &str) -> Option<&str> {
    let t = text.trim().trim_start_matches('*').trim();
    let t = t.split('[').next().unwrap_or(t).trim();
    (!t.is_empty()).then_some(t)
}

/// The field's type declared by the owner's struct, in the package — or by
/// a struct the owner embeds, following promoted fields the way Go does: a
/// `range` or `<-` over a slice or a map field is not a channel receive. A
/// field whose declaration is not found matches nothing.
fn is_chan_field(
    fields: &HashMap<(u32, &str), &[Attribute]>,
    dir: u32,
    owner: &str,
    field: &str,
) -> bool {
    let mut visited = BTreeSet::new();
    chan_field_in(fields, dir, owner, field, &mut visited)
}

fn chan_field_in<'a>(
    fields: &HashMap<(u32, &'a str), &'a [Attribute]>,
    dir: u32,
    owner: &'a str,
    field: &str,
    visited: &mut BTreeSet<(u32, &'a str)>,
) -> bool {
    if !visited.insert((dir, owner)) {
        return false;
    }
    let Some(attrs) = fields.get(&(dir, owner)) else {
        return false;
    };
    for a in *attrs {
        if a.name == field {
            let t = a.type_annotation.trim();
            return t.starts_with("chan") || t.starts_with("<-chan");
        }
    }
    // A promoted field: the field of an embedded struct. Only a struct
    // declared in the same package can be looked up.
    for a in *attrs {
        if !a.name.is_empty() {
            continue;
        }
        if let Some(base) = bare_type(&a.type_annotation) {
            if chan_field_in(fields, dir, base, field, visited) {
                return true;
            }
        }
    }
    false
}

/// Async edges for Go files. `files` and `file_dir` are in the call graph's
/// file order; `node_of` maps a function id to its node index.
pub(super) fn edges(
    files: &[(&str, &FileData)],
    file_dir: &[u32],
    node_of: &dyn Fn(&str) -> Option<u32>,
) -> Vec<RawEdge> {
    // (package dir, owner type, field) -> senders (node, line) / receivers
    // (node). Senders and receivers on different types never match.
    let mut sends: HashMap<ChanKey, Vec<(u32, u32)>> = HashMap::new();
    let mut recvs: HashMap<ChanKey, BTreeSet<u32>> = HashMap::new();
    // (package dir, type name) -> the type's fields, for the channel check.
    let mut fields: HashMap<(u32, &str), &[Attribute]> = HashMap::new();
    // (package dir, name) -> the type of a package variable declared with a
    // type: the owner of `pq.queue` is visible in every file of the package.
    let mut pkg_vars: HashMap<(u32, &str), &str> = HashMap::new();
    let mut funcs: Vec<(&Function, u32)> = Vec::new();
    for (i, &(_, fd)) in files.iter().enumerate() {
        if fd.language != "go" {
            continue;
        }
        let dir = file_dir[i];
        funcs.extend(fd.functions.iter().map(|f| (f, dir)));
        for v in fd
            .global_vars
            .iter()
            .filter(|v| !v.type_annotation.is_empty())
        {
            pkg_vars
                .entry((dir, v.name.as_str()))
                .or_insert(v.type_annotation.as_str());
        }
        for c in &fd.classes {
            fields
                .entry((dir, c.name.as_str()))
                .or_insert(&c.attributes);
            funcs.extend(c.methods.iter().map(|m| (m, dir)));
        }
    }
    for (f, dir) in funcs {
        let Some(go) = f.lang_info.go.as_deref() else {
            continue;
        };
        if go.chan_sends.is_empty() && go.chan_recvs.is_empty() {
            continue;
        }
        let Some(node) = node_of(&f.id) else {
            continue;
        };
        for op in &go.chan_sends {
            if let Some(owner) = owner_type(f, dir, op, &pkg_vars) {
                sends
                    .entry((dir, owner, op.field.as_str()))
                    .or_default()
                    .push((node, op.line as u32));
            }
        }
        for op in &go.chan_recvs {
            let Some(owner) = owner_type(f, dir, op, &pkg_vars) else {
                continue;
            };
            if !is_chan_field(&fields, dir, owner, &op.field) {
                continue;
            }
            recvs
                .entry((dir, owner, op.field.as_str()))
                .or_default()
                .insert(node);
        }
    }

    let mut out = Vec::new();
    let mut keys: Vec<_> = sends.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let Some(rx) = recvs.get(&key) else {
            continue;
        };
        if rx.len() > MAX_RECEIVERS {
            continue;
        }
        for &(from, line) in &sends[&key] {
            for &to in rx {
                if from != to {
                    out.push(RawEdge {
                        from,
                        to,
                        line,
                        kind: EDGE_ASYNC,
                        conditional: false,
                    });
                }
            }
        }
    }
    out.sort_unstable_by_key(|e| (e.from, e.to, e.line));
    out.dedup_by_key(|e| (e.from, e.to));
    out
}
