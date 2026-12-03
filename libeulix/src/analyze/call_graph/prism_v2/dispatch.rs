// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

//! Inferred "dispatch" edges across Go interfaces.
//!
//! A call through an interface value (`s.store.Save()` with a field
//! `store Store`) resolves to the interface's method declaration, which has
//! no body. The code that runs is a method of a type implementing the
//! interface, and the syntax graph has no edge to it: `callers` of
//! `DB.Save` misses every call made through `Store`, and `trace` stops at the
//! interface. Go types implement interfaces structurally: an implementer
//! here is a project type whose methods include every method the interface
//! declares, by name AND by signature (parameter and result types; names
//! don't count). Each call to an interface method gets an edge to the
//! same-named method of each implementer, labelled "dispatch" so readers can
//! tell it was inferred.

use std::collections::{BTreeSet, HashMap};

use crate::struc::kb_struct::{FileData, Function};

use super::{RawEdge, Resolver, EDGE_CALL, EDGE_DISPATCH};

/// An interface with more implementers than this (`io.Writer`-like, or one
/// with a single common method such as `Close`) links too much to be useful.
pub(super) const MAX_IMPLEMENTERS: usize = 6;

/// Two declarations of the same method name count as one method when Go
/// would: the parameter types (as the parser recorded them) and the result
/// types must match; parameter names don't count, and neither do the names
/// of named results (`(n int, err error)` and `(int, error)` are the same
/// signature). A type the parser could not record keeps the name-only
/// match, which is what the previous behavior always did.
fn same_signature(a: Option<&Function>, b: Option<&Function>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return true;
    };
    let param_types = |f: &Function| -> Option<Vec<String>> {
        let mut types = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let t = p.type_annotation.trim();
            if t.is_empty() {
                return None;
            }
            types.push(normalize_types(t));
        }
        Some(types)
    };
    let (pa, pb) = (param_types(a), param_types(b));
    let params_match = match (pa, pb) {
        (Some(x), Some(y)) => x == y,
        _ => true,
    };
    params_match && result_types(&a.return_type) == result_types(&b.return_type)
}

/// Recorded Go type text, made comparable: runs of whitespace collapse to
/// one space and spaces next to punctuation go away, so `struct { A int }`
/// equals `struct{A int}` and `[] byte` equals `[]byte`. The space between
/// two identifiers stays, so `chan int` and `chanint` stay different types.
fn normalize_types(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let is_punct = |c: char| {
        matches!(
            c,
            '{' | '}' | '(' | ')' | '[' | ']' | ',' | '<' | '>' | '*' | '&' | '.' | '-'
        )
    };
    let mut out = String::with_capacity(collapsed.len());
    let mut chars = collapsed.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ' ' {
            let next_to_punct = out.chars().last().is_some_and(is_punct)
                || chars.peek().is_some_and(|&n| is_punct(n));
            if next_to_punct {
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// The result types of a method, from the parser's raw result text: a
/// depth-aware split of the parenthesized list with result names dropped.
/// Only a bare identifier can be a name (`n int` -> `int`); a type keyword
/// is an identifier too (`chan int` is never a name), and so is nothing
/// else (`func(int)`, `map[string]int`, `*T`, `interface{…}` are types, not
/// names).
fn result_types(text: &str) -> Vec<String> {
    let inner = text
        .trim()
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or(text.trim());
    let mut depth = 0i32;
    let mut start = 0;
    let mut parts = Vec::new();
    for (i, c) in inner.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts
        .into_iter()
        .map(|part| {
            let mut words = part.split_whitespace();
            let first = words.next().unwrap_or_default();
            let rest = words.collect::<Vec<_>>().join(" ");
            let is_name = !first.is_empty()
                && first.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !is_type_word(first);
            normalize_types(if rest.is_empty() || !is_name {
                part
            } else {
                &rest // a result name: the type follows it
            })
        })
        .collect()
}

/// The keywords that can open a Go type: a leading `chan` is part of the
/// type, not the name of a result.
fn is_type_word(word: &str) -> bool {
    matches!(
        word,
        "chan" | "struct" | "interface" | "map" | "func" | "const" | "var" | "type"
    )
}

/// Dispatch edges for the calls in `call_edges` that reach a Go interface
/// method. `files` carries the parsed declarations, for the signatures.
pub(super) fn edges(
    r: &Resolver,
    files: &[(&str, &FileData)],
    call_edges: &[RawEdge],
) -> Vec<RawEdge> {
    let go = |method: u32| r.languages[r.nodes[method as usize].file as usize] == "go";
    let is_iface_method = |method: u32| r.nodes[method as usize].id.starts_with("ifacemethod_");
    if !call_edges
        .iter()
        .any(|e| e.kind == EDGE_CALL && is_iface_method(e.to))
    {
        return Vec::new();
    }

    // Node index -> the parsed declaration, for signature comparison.
    let mut decl: HashMap<u32, &Function> = HashMap::new();
    for (_, fd) in files {
        if fd.language != "go" {
            continue;
        }
        for f in fd
            .functions
            .iter()
            .chain(fd.classes.iter().flat_map(|c| c.methods.iter()))
        {
            if let Some(&i) = r.node_map.get(f.id.as_str()) {
                decl.insert(i, f);
            }
        }
    }

    // Owner -> the names of its methods; concrete owners by method name.
    let mut names: HashMap<u32, BTreeSet<&str>> = HashMap::new();
    let mut owners_of: HashMap<&str, Vec<u32>> = HashMap::new();
    let mut ifaces: BTreeSet<u32> = BTreeSet::new();
    for &(owner, name, method) in r.methods {
        if !go(method) {
            continue;
        }
        names.entry(owner).or_default().insert(name);
        if is_iface_method(method) {
            ifaces.insert(owner);
        } else {
            owners_of.entry(name).or_default().push(owner);
        }
    }

    // Interface -> its implementers (none when there are too many). An
    // implementer must cover every method by name, and each pair must agree
    // on the signature Go compares.
    let mut implementers: HashMap<u32, Vec<u32>> = HashMap::new();
    for iface in ifaces {
        let wanted = &names[&iface];
        let Some(first) = wanted.iter().next() else {
            continue;
        };
        let mut found: Vec<u32> = owners_of
            .get(first)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&t| {
                t != iface
                    && names.get(&t).is_some_and(|have| {
                        wanted.is_subset(have)
                            && wanted.iter().all(|name| {
                                match (r.own_method(iface, name), r.own_method(t, name)) {
                                    (Some(a), Some(b)) => same_signature(
                                        decl.get(&a).map(|f| &**f),
                                        decl.get(&b).map(|f| &**f),
                                    ),
                                    _ => true,
                                }
                            })
                    })
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        if !found.is_empty() && found.len() <= MAX_IMPLEMENTERS {
            implementers.insert(iface, found);
        }
    }

    let mut out = Vec::new();
    for e in call_edges
        .iter()
        .filter(|e| e.kind == EDGE_CALL && is_iface_method(e.to))
    {
        let target = &r.nodes[e.to as usize];
        let Some(iface) = target.owner.and_then(|o| r.node_map.get(o)) else {
            continue;
        };
        for &ty in implementers.get(iface).into_iter().flatten() {
            if let Some(method) = r.own_method(ty, target.name.as_ref()) {
                if method != e.from {
                    out.push(RawEdge {
                        from: e.from,
                        to: method,
                        line: e.line,
                        kind: EDGE_DISPATCH,
                        conditional: e.conditional,
                    });
                }
            }
        }
    }
    out.sort_unstable_by_key(|e| (e.from, e.to, e.line));
    out.dedup_by_key(|e| (e.from, e.to));
    out
}
