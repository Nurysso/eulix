// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0
//
//! False Go call-graph edges from dev (bdd4a67): a `dispatch` edge to a
//! method with the same name but a different signature, `async` edges
//! between same-named fields of different types (including a `range` over a
//! slice), and `inferred` edges on package variables whose type is declared.
//! Each bug test is paired with a control that must keep its edge.
use libeulix::analyze::call_graph::prism_v2::build_call_graph_v2;
use libeulix::grammar_files::parse_source;
use libeulix::struc::kb_struct::CallGraph;
use std::path::Path;

fn graph(sources: &[(&str, &str)]) -> CallGraph {
    let files = sources
        .iter()
        .map(|(file, source)| {
            (
                file.to_string(),
                parse_source(Path::new(file), source).unwrap().1,
            )
        })
        .collect();
    build_call_graph_v2(&files)
}

fn kind(g: &CallGraph, from: &str, to: &str) -> Option<String> {
    g.edges
        .iter()
        .find(|e| e.from == from && e.to == to)
        .map(|e| e.edge_type.clone())
}

// ───────────────────────────── dispatch signatures ─────────────────────────────

/// Go types implement interfaces on signatures, not only method names:
/// `Cache.Put([]byte)` is no `Writer` (`Put(string, int) bool`), so a call
/// through the interface must not get a dispatch edge to it.
#[test]
fn no_dispatch_to_a_method_with_a_different_signature() {
    let g = graph(&[(
        "c.go",
        "package demo\n\ntype Writer interface {\n\tPut(key string, n int) bool\n}\n\ntype Cache struct{}\n\nfunc (c *Cache) Put(v []byte) bool { return true }\n\ntype Svc struct {\n\tw Writer\n}\n\nfunc (s *Svc) Store() { s.w.Put(\"k\", 2) }\n",
    )]);
    assert!(
        !g.edges
            .iter()
            .any(|e| e.from == "method_Svc_Store::c.go" && e.edge_type == "dispatch"),
        "dispatch edge to a non-implementer: {:?}",
        g.edges
    );
}

/// The same name with matching parameters but a different result type is
/// still not an implementer.
#[test]
fn no_dispatch_when_the_result_type_differs() {
    let g = graph(&[(
        "r.go",
        "package demo\n\ntype Store interface {\n\tSave(x int) error\n}\n\ntype DB struct{}\n\nfunc (d *DB) Save(x int) bool { return true }\n\ntype Svc struct {\n\tstore Store\n}\n\nfunc (s *Svc) Run() { s.store.Save(1) }\n",
    )]);
    assert!(
        !g.edges
            .iter()
            .any(|e| e.from == "method_Svc_Run::r.go" && e.edge_type == "dispatch"),
        "dispatch edge to a method whose result type differs: {:?}",
        g.edges
    );
}

/// A real implementer — same parameters, same result — keeps its dispatch
/// edge.
#[test]
fn a_matching_signature_still_dispatches() {
    let g = graph(&[(
        "m.go",
        "package demo\n\ntype Writer interface {\n\tPut(key string, n int) bool\n}\n\ntype Memo struct{}\n\nfunc (m *Memo) Put(key string, n int) bool { return false }\n\ntype App struct {\n\tw Writer\n}\n\nfunc (a *App) Store() { a.w.Put(\"k\", 2) }\n",
    )]);
    assert_eq!(
        kind(&g, "method_App_Store::m.go", "method_Memo_Put::m.go").as_deref(),
        Some("dispatch")
    );
}

/// Two same-named methods with different signatures: only the type whose
/// method matches the interface gets the dispatch edge.
#[test]
fn same_named_methods_on_two_types_choose_by_signature() {
    let g = graph(&[(
        "t.go",
        "package demo\n\ntype Writer interface {\n\tPut(key string, n int) bool\n}\n\ntype Cache struct{}\n\nfunc (c *Cache) Put(v []byte) bool { return true }\n\ntype Memo struct{}\n\nfunc (m *Memo) Put(key string, n int) bool { return false }\n\ntype App struct {\n\tw Writer\n}\n\nfunc (a *App) Store() { a.w.Put(\"k\", 2) }\n",
    )]);
    assert_eq!(
        kind(&g, "method_App_Store::t.go", "method_Memo_Put::t.go").as_deref(),
        Some("dispatch")
    );
    assert_eq!(
        kind(&g, "method_App_Store::t.go", "method_Cache_Put::t.go"),
        None
    );
}

// ─────────────────────────────── channel owners ───────────────────────────────

/// Two different structs can each have a field named `queue`; their channels
/// are unrelated and must not be linked.
#[test]
fn no_async_edge_between_same_named_fields_of_different_types() {
    let g = graph(&[(
        "m.go",
        "package demo\n\ntype A struct{ queue chan int }\ntype B struct{ queue chan string }\n\nfunc (a *A) produce() { a.queue <- 1 }\nfunc (b *B) consume() {\n\tfor x := range b.queue {\n\t\t_ = x\n\t}\n}\n",
    )]);
    assert!(
        !g.edges.iter().any(|e| e.edge_type == "async"),
        "async edge across different structs: {:?}",
        g.edges
    );
}

/// A `range` over a slice field is not a channel receive: no async edge to
/// it, even when another type's same-named field is a channel.
#[test]
fn no_async_edge_from_a_range_over_a_slice() {
    let g = graph(&[(
        "x.go",
        "package demo\n\ntype A struct {\n\titems []int\n}\n\ntype B struct {\n\titems chan int\n}\n\nfunc (a *A) iterate() {\n\tfor i := range a.items {\n\t\t_ = i\n\t}\n}\n\nfunc (b *B) produce() { b.items <- 1 }\n",
    )]);
    assert!(
        !g.edges.iter().any(|e| e.edge_type == "async"),
        "async edge to a range over a slice: {:?}",
        g.edges
    );
}

/// A send and a receive on the same channel field of the same type, through
/// the receiver, still link.
#[test]
fn a_send_and_a_receive_on_the_same_channel_field_still_link() {
    let g = graph(&[(
        "q.go",
        "package demo\n\ntype Msg struct{}\n\ntype Queue struct {\n\tqueue chan Msg\n}\n\nfunc (q *Queue) produce() { q.queue <- Msg{} }\nfunc (q *Queue) consume() {\n\tfor m := range q.queue {\n\t\t_ = m\n\t}\n}\n",
    )]);
    assert_eq!(
        kind(
            &g,
            "method_Queue_produce::q.go",
            "method_Queue_consume::q.go"
        )
        .as_deref(),
        Some("async")
    );
}

/// The owner type of a parameter is declared, so a param-rooted channel
/// (the bifrost shape) still links sender and receiver.
#[test]
fn a_param_rooted_channel_on_the_same_type_still_links() {
    let g = graph(&[(
        "b.go",
        "package demo\n\ntype Msg struct{}\n\ntype Queue struct {\n\tqueue chan Msg\n}\n\nfunc tryRequest(pq *Queue, m Msg) {\n\tpq.queue <- m\n}\n\nfunc requestWorker(pq *Queue) {\n\tfor m := range pq.queue {\n\t\t_ = m\n\t}\n}\n",
    )]);
    assert_eq!(
        kind(&g, "func_tryRequest::b.go", "func_requestWorker::b.go").as_deref(),
        Some("async")
    );
}

// ─────────────────────────── typed package variables ───────────────────────────

/// A receiver whose type is declared (here a package-level `var w Worker`)
/// is never guessed: the only `RunLLMPreHooks` in the project belongs to
/// `Hooks`, not to `w`.
#[test]
fn no_inferred_edge_on_a_global_var_with_a_declared_type() {
    let g = graph(&[(
        "k.go",
        "package demo\n\ntype Hooks struct{}\n\nfunc (h *Hooks) RunLLMPreHooks() {}\n\ntype Worker struct{}\n\nfunc (w *Worker) DoWork() {}\n\nvar w Worker\n\nfunc global() { w.RunLLMPreHooks() }\n",
    )]);
    assert!(
        !g.edges.iter().any(|e| e.edge_type == "inferred"),
        "inferred edge despite a declared receiver type: {:?}",
        g.edges
    );
}

/// A package variable with NO declared type is still guessed, as before.
#[test]
fn a_global_var_without_a_declared_type_still_infers() {
    let g = graph(&[(
        "g.go",
        "package demo\n\ntype Hooks struct{}\n\nfunc (h *Hooks) RunLLMPreHooks() {}\n\nvar registry = lookup()\n\nfunc lookup() interface{} { return nil }\n\nfunc global() { registry.RunLLMPreHooks() }\n",
    )]);
    assert_eq!(
        kind(&g, "func_global::g.go", "method_Hooks_RunLLMPreHooks::g.go").as_deref(),
        Some("inferred")
    );
}

/// A local of unknown type is still guessed, as before.
#[test]
fn a_local_without_a_type_still_infers() {
    let g = graph(&[(
        "l.go",
        "package demo\n\ntype Hooks struct{}\n\nfunc (h *Hooks) RunLLMPreHooks() {}\n\nfunc local(f interface{}) {\n\tx := f\n\tx.RunLLMPreHooks()\n}\n",
    )]);
    assert_eq!(
        kind(&g, "func_local::l.go", "method_Hooks_RunLLMPreHooks::l.go").as_deref(),
        Some("inferred")
    );
}

// ─────────────── real edges the name-only passes must keep ───────────────

/// The same Go signature spelled with a named func-typed result on one side
/// and an unnamed one on the other (`Handle() (h func(int) error)` vs
/// `Handle() func(int) error`): a result name is only ever a bare
/// identifier, so `func(int)` is part of the type, not a name.
#[test]
fn a_named_func_result_matches_the_unnamed_interface_spelling() {
    let g = graph(&[(
        "f.go",
        "package demo\n\ntype Handler interface {\n\tHandle() func(int) error\n}\n\ntype Real struct{}\n\nfunc (r *Real) Handle() (h func(int) error) { return nil }\n\ntype App struct {\n\th Handler\n}\n\nfunc (a *App) Run() { a.h.Handle() }\n",
    )]);
    assert_eq!(
        kind(&g, "method_App_Run::f.go", "method_Real_Handle::f.go").as_deref(),
        Some("dispatch"),
        "real implementer with a func-typed result lost: {:?}",
        g.edges
    );
}

/// Control: the same func-typed result, unnamed on both sides, keeps its
/// edge (isolates the named/unnamed asymmetry of the test above).
#[test]
fn a_func_result_unnamed_on_both_sides_still_dispatches() {
    let g = graph(&[(
        "u.go",
        "package demo\n\ntype Handler interface {\n\tHandle() func(int) error\n}\n\ntype Real struct{}\n\nfunc (r *Real) Handle() func(int) error { return nil }\n\ntype App struct {\n\th Handler\n}\n\nfunc (a *App) Run() { a.h.Handle() }\n",
    )]);
    assert_eq!(
        kind(&g, "method_App_Run::u.go", "method_Real_Handle::u.go").as_deref(),
        Some("dispatch")
    );
}

/// Whitespace-insensitive result types: `struct{A int}` and
/// `struct { A int }` are one type, while the space between two
/// identifiers (`chan int`) is not whitespace.
#[test]
fn struct_result_spelling_differs_only_in_whitespace() {
    let g = graph(&[(
        "s.go",
        "package demo\n\ntype Holder interface {\n\tMake() struct{ N int }\n}\n\ntype Real struct{}\n\nfunc (r *Real) Make() struct { N int } { return struct{ N int }{} }\n\ntype App struct {\n\th Holder\n}\n\nfunc (a *App) Run() { a.h.Make() }\n",
    )]);
    assert_eq!(
        kind(&g, "method_App_Run::s.go", "method_Real_Make::s.go").as_deref(),
        Some("dispatch"),
        "implementer lost over whitespace in a struct-typed result: {:?}",
        g.edges
    );
}

/// The channel field is promoted from an embedded struct (`Sub.Base.queue`):
/// sender and receiver share one real channel, so the async edge must
/// survive the owner-type keying.
#[test]
fn async_edge_through_a_promoted_channel_field_still_links() {
    let g = graph(&[(
        "e.go",
        "package demo\n\ntype Msg struct{}\n\ntype Base struct {\n\tqueue chan Msg\n}\n\ntype Sub struct {\n\tBase\n}\n\nfunc (s *Sub) produce(m Msg) { s.queue <- m }\n\nfunc (s *Sub) consume() {\n\tfor m := range s.queue {\n\t\t_ = m\n\t}\n}\n",
    )]);
    assert_eq!(
        kind(&g, "method_Sub_produce::e.go", "method_Sub_consume::e.go").as_deref(),
        Some("async"),
        "async edge through a promoted field lost: {:?}",
        g.edges
    );
}

/// The selector root is a typed package variable declared in a DIFFERENT
/// file of the same package (`var pq *Queue` in state.go, the channel ops in
/// handlers.go): the owner type is declared in the package, so the async
/// edge must survive.
#[test]
fn async_edge_via_a_typed_global_declared_in_another_file() {
    let g = graph(&[
        (
            "pkg/state.go",
            "package demo\n\ntype Msg struct{}\n\ntype Queue struct {\n\tqueue chan Msg\n}\n\nvar pq *Queue\n",
        ),
        ("pkg/send.go", "package demo\n\nfunc produce(m Msg) { pq.queue <- m }\n"),
        (
            "pkg/recv.go",
            "package demo\n\nfunc consume() {\n\tfor m := range pq.queue {\n\t\t_ = m\n\t}\n}\n",
        ),
    ]);
    assert_eq!(
        kind(&g, "func_produce::pkg/send.go", "func_consume::pkg/recv.go").as_deref(),
        Some("async"),
        "async edge via same-package global in another file lost: {:?}",
        g.edges
    );
}
