// Copyright 2025-2026 Dawood K. (Nurysso)
// SPDX-License-Identifier: Apache-2.0

use super::slim::{slim, strip_emitted};
use libeulix::analyze::call_graph::prism_v2::build_call_graph_v2;
use libeulix::grammar_files::parse_source;
use std::collections::BTreeMap;
use std::path::Path;

#[test]
fn slimming_keeps_receiver_resolution_and_imports() {
    for ext in ["py", "ts", "rs"] {
        let mut structure = BTreeMap::new();
        for stem in ["app", "base", "helpers"] {
            let file = format!("{stem}.{ext}");
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../libeulix/tests/fixtures/method_calls")
                .join(&file);
            let (_, mut fd) =
                parse_source(Path::new(&file), &std::fs::read_to_string(fixture).unwrap()).unwrap();
            slim(&mut fd);
            strip_emitted(&mut fd);
            structure.insert(file, fd);
        }
        let graph = build_call_graph_v2(&structure);
        for (from, to) in [
            (
                format!("method_Client_run::app.{ext}"),
                format!("method_Base_inherited::base.{ext}"),
            ),
            (
                format!("func_imported::app.{ext}"),
                format!("func_helper::helpers.{ext}"),
            ),
        ] {
            assert!(
                graph.edges.iter().any(|e| e.from == from && e.to == to),
                "missing {from} -> {to}"
            );
        }
        assert!(!graph
            .edges
            .iter()
            .any(|e| e.from == format!("method_Client_run::app.{ext}")
                && e.to == format!("func_send::app.{ext}")));
    }
}

#[test]
fn slimming_keeps_project_reexports() {
    let mut structure = BTreeMap::new();
    for (file, source) in [
        (
            "app.ts",
            "import * as core from './index'; function run() { core.publicName(); }",
        ),
        ("index.ts", "export * from './middle';"),
        (
            "middle.ts",
            "export { actual as publicName } from './impl';",
        ),
        ("impl.ts", "export function actual() {}"),
    ] {
        let (_, mut fd) = parse_source(Path::new(file), source).unwrap();
        slim(&mut fd);
        strip_emitted(&mut fd);
        structure.insert(file.to_owned(), fd);
    }
    assert!(build_call_graph_v2(&structure)
        .edges
        .iter()
        .any(|e| { e.from == "func_run::app.ts" && e.to == "func_actual::impl.ts" }));
}

fn slimmed(sources: &[(&str, &str)]) -> BTreeMap<String, libeulix::struc::kb_struct::FileData> {
    sources
        .iter()
        .map(|(file, source)| {
            let (_, mut fd) = parse_source(Path::new(file), source).unwrap();
            slim(&mut fd);
            strip_emitted(&mut fd);
            (file.to_string(), fd)
        })
        .collect()
}

fn call_targets(
    structure: &BTreeMap<String, libeulix::struc::kb_struct::FileData>,
    opts: &libeulix::analyze::call_graph::prism_v2::CallGraphOptions,
    from: &str,
) -> Vec<String> {
    let graph = libeulix::analyze::call_graph::prism_v2::build_with(structure, opts);
    let mut targets: Vec<String> = graph
        .edges
        .iter()
        .filter(|e| e.edge_type == "call" && e.from == from)
        .map(|e| e.to.clone())
        .collect();
    targets.sort();
    targets
}

// PRISM-5: the receiver, the imports and the declared types of variables and
// fields are what types a Go receiver; all of them must outlive slimming.
#[test]
fn slimming_keeps_what_go_receivers_need() {
    let structure = slimmed(&[
        (
            "main.go",
            "package main\n\nimport (\n\t\"fmt\"\n\t\"example.com/demo/sub\"\n)\n\ntype Group struct{}\n\nfunc (g *Group) GET() {}\n\ntype Engine struct {\n\tGroup\n\tstore *Store\n}\n\ntype Store struct{}\n\nfunc (s *Store) Save() { s.load() }\nfunc (s *Store) load() {}\n\nfunc Println() {}\nfunc Helper() {}\n\nfunc run(e *Engine, unknown interface{}) {\n\te.GET()\n\te.Group.GET()\n\te.store.Save()\n\tm := &Store{}\n\tm.load()\n\tsub.Helper()\n\tfmt.Println()\n\tunknown.Save()\n}\n",
        ),
        ("sub/sub.go", "package sub\n\nfunc Helper() {}\n"),
    ]);
    let opts = libeulix::analyze::call_graph::prism_v2::CallGraphOptions {
        go_modules: vec![(String::new(), "example.com/demo".to_string())],
        ..Default::default()
    };
    assert_eq!(
        call_targets(&structure, &opts, "func_run::main.go"),
        [
            "func_Helper::sub/sub.go",
            "method_Group_GET::main.go",
            "method_Store_Save::main.go",
            "method_Store_load::main.go",
        ]
    );
    assert_eq!(
        call_targets(&structure, &opts, "method_Store_Save::main.go"),
        ["method_Store_load::main.go"]
    );
}

// A local declared from a call is typed by the callee's declared result
// (`pipe := e.getPipe()`); both must outlive slimming.
#[test]
fn slimming_keeps_what_typed_locals_need() {
    let structure = slimmed(&[(
        "main.go",
        "package main\n\ntype Pipe struct{}\n\nfunc (p *Pipe) Run() {}\n\ntype Engine struct{}\n\nfunc (e *Engine) getPipe() (*Pipe, error) { return nil, nil }\n\nfunc (e *Engine) Handle() {\n\tpipe, _ := e.getPipe()\n\tpipe.Run()\n}\n",
    )]);
    assert_eq!(
        call_targets(
            &structure,
            &Default::default(),
            "method_Engine_Handle::main.go"
        ),
        ["method_Engine_getPipe::main.go", "method_Pipe_Run::main.go"]
    );
}

#[test]
fn slimming_keeps_what_java_receivers_need() {
    let structure = slimmed(&[
        (
            "app/App.java",
            "package app;\nimport lib.Tool;\nimport java.util.List;\npublic class App extends Base {\n  private Tool tool;\n  void run(Tool param, List<Tool> list) {\n    tool.use();\n    param.use();\n    Tool local = new Tool();\n    local.use();\n    inherited();\n    Tool.make();\n    list.use();\n    var unknown = make();\n    unknown.use();\n  }\n  Object make() { return null; }\n}\nclass Base { void inherited() {} }\n",
        ),
        (
            "lib/Tool.java",
            "package lib;\npublic class Tool { public Tool() {} public void use() {} public static void make() {} }\n",
        ),
    ]);
    let opts = Default::default();
    assert_eq!(
        call_targets(&structure, &opts, "method_App_run::app/App.java"),
        [
            "ctor_Tool_Tool::lib/Tool.java",
            "method_App_make::app/App.java",
            "method_Base_inherited::app/App.java",
            "method_Tool_make::lib/Tool.java",
            "method_Tool_use::lib/Tool.java",
        ]
    );
}

// Slimming exists to bound memory: only names and declared types stay.
#[test]
fn slimming_keeps_nothing_else_for_go_and_java() {
    let structure = slimmed(&[
        (
            "main.go",
            "package main\n\ntype Store struct {\n\tname string `json:\"n\"`\n}\n\n// Save saves.\nfunc (s *Store) Save(n int) error {\n\tif n > 0 {\n\t\treturn nil\n\t}\n\tx := 1\n\t_ = x\n\treturn nil\n}\n",
        ),
        (
            "App.java",
            "public class App {\n  private int count = 0;\n  int run(int n) throws Exception { int x = n; if (x > 0) { return x; } return 0; }\n}\n",
        ),
    ]);
    for (file, fd) in &structure {
        assert!(fd.security_notes.is_empty());
        // Go keeps package variables with a declared type (a receiver whose
        // type is known is never guessed); the other languages keep none.
        assert!(
            fd.global_vars.is_empty() || file.ends_with(".go"),
            "{file}: global vars"
        );
        for class in &fd.classes {
            for attr in &class.attributes {
                assert_eq!(attr.value, None, "{file}: field value");
            }
            for f in &class.methods {
                assert!(f.signature.is_empty(), "{file}: signature");
                // A Go result types the locals declared from a call to it,
                // and Go parameter types decide interface dispatch.
                assert!(
                    f.return_type.is_empty() || file.ends_with(".go"),
                    "{file}: return type"
                );
                assert!(f.control_flow.branches.is_empty(), "{file}: control flow");
                assert!(
                    f.params.iter().all(|p| p.type_annotation.is_empty()) || file.ends_with(".go"),
                    "{file}: parameter types"
                );
                for v in &f.variables {
                    assert!(
                        v.scope.is_empty()
                            && v.defined_at.is_none()
                            && v.transformations.is_empty()
                            && v.used_in.is_empty(),
                        "{file}: variable {}",
                        v.name
                    );
                }
                let go = f.lang_info.go.as_deref();
                assert!(go.is_none_or(|g| g.type_params.is_empty() && !g.returns_error));
                assert!(f.lang_info.java.is_none(), "{file}: java info");
            }
        }
    }
    // Other languages keep no variables at all.
    let other = slimmed(&[("app.py", "def run(a):\n    b = a\n    return b\n")]);
    assert!(other["app.py"].functions[0].variables.is_empty());
}

// Agent-Improvements J: a send on a field channel links to the goroutine that
// receives from it (bifrost: tryRequest -> pq.queue -> requestWorker), as an
// inferred "async" edge that survives slimming. Local channels and fields
// nobody sends on make no edge.
#[test]
fn go_field_channels_become_async_edges() {
    let src = "package core\n\n\
type Msg struct{}\n\
type Queue struct {\n\tqueue chan Msg\n\titems []Msg\n}\n\
type Bifrost struct{}\n\n\
func (b *Bifrost) tryRequest(pq *Queue, m Msg) {\n\tselect {\n\tcase pq.queue <- m:\n\tdefault:\n\t}\n}\n\n\
func (b *Bifrost) requestWorker(pq *Queue) {\n\tfor msg := range pq.queue {\n\t\t_ = msg\n\t}\n}\n\n\
func drain(pq *Queue) {\n\t<-pq.queue\n}\n\n\
func walkItems(pq *Queue) {\n\tfor _, it := range pq.items {\n\t\t_ = it\n\t}\n}\n\n\
func local() {\n\tch := make(chan int)\n\tgo func() { ch <- 1 }()\n\t<-ch\n}\n";
    let structure = slimmed(&[("core/bifrost.go", src)]);
    let graph = build_call_graph_v2(&structure);
    let mut asyncs: Vec<(String, String, usize)> = graph
        .edges
        .iter()
        .filter(|e| e.edge_type == "async")
        .map(|e| (e.from.clone(), e.to.clone(), e.call_site_line))
        .collect();
    asyncs.sort();
    let ids: Vec<(&str, &str)> = asyncs
        .iter()
        .map(|(f, t, _)| (f.as_str(), t.as_str()))
        .collect();
    assert_eq!(ids.len(), 2, "{asyncs:?}");
    assert!(
        ids.iter().all(|(f, _)| f.contains("tryRequest")),
        "{asyncs:?}"
    );
    assert!(
        ids.iter().any(|(_, t)| t.contains("requestWorker")),
        "{asyncs:?}"
    );
    assert!(ids.iter().any(|(_, t)| t.contains("drain")), "{asyncs:?}");
    // The edge points at the send.
    assert!(asyncs.iter().all(|(_, _, line)| *line == 12), "{asyncs:?}");
}

// PR 2 (issue #173): the three false Go edges on dev, through the slimmed
// structure the parser really builds the call graph from. Slimming must keep
// what these passes read: Go parameter types (dispatch signatures) and
// package variables with a declared type (go_unique).
#[test]
fn slimmed_pipeline_rejects_a_dispatch_edge_with_a_wrong_signature() {
    let structure = slimmed(&[(
        "c.go",
        "package demo\n\ntype Writer interface {\n\tPut(key string, n int) bool\n}\n\ntype Cache struct{}\n\nfunc (c *Cache) Put(v []byte) bool { return true }\n\ntype Memo struct{}\n\nfunc (m *Memo) Put(key string, n int) bool { return false }\n\ntype App struct {\n\tw Writer\n}\n\nfunc (a *App) Store() { a.w.Put(\"k\", 2) }\n",
    )]);
    let graph = build_call_graph_v2(&structure);
    let dispatches: Vec<&str> = graph
        .edges
        .iter()
        .filter(|e| e.from == "method_App_Store::c.go" && e.edge_type == "dispatch")
        .map(|e| e.to.as_str())
        .collect();
    assert_eq!(dispatches, ["method_Memo_Put::c.go"]);
}

#[test]
fn slimmed_pipeline_rejects_an_inferred_edge_on_a_typed_package_var() {
    let structure = slimmed(&[(
        "k.go",
        "package demo\n\ntype Hooks struct{}\n\nfunc (h *Hooks) RunLLMPreHooks() {}\n\ntype Worker struct{}\n\nfunc (w *Worker) DoWork() {}\n\nvar w Worker\n\nfunc global() { w.RunLLMPreHooks() }\n",
    )]);
    let graph = build_call_graph_v2(&structure);
    assert!(
        !graph.edges.iter().any(|e| e.edge_type == "inferred"),
        "inferred edge despite a declared receiver type: {:?}",
        graph.edges
    );
}

#[test]
fn slimmed_pipeline_rejects_an_async_edge_between_same_named_fields() {
    let structure = slimmed(&[(
        "m.go",
        "package demo\n\ntype A struct{ queue chan int }\ntype B struct{ queue chan string }\n\nfunc (a *A) produce() { a.queue <- 1 }\nfunc (b *B) consume() {\n\tfor x := range b.queue {\n\t\t_ = x\n\t}\n}\n",
    )]);
    let graph = build_call_graph_v2(&structure);
    assert!(
        !graph.edges.iter().any(|e| e.edge_type == "async"),
        "async edge across different structs: {:?}",
        graph.edges
    );
}

// The async pass types a selector root from a package variable declared in
// any file of the package; slimming must keep those variables for Go.
#[test]
fn slimmed_pipeline_keeps_an_async_edge_via_a_global_in_another_file() {
    let structure = slimmed(&[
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
    let graph = build_call_graph_v2(&structure);
    assert!(
        graph.edges.iter().any(|e| {
            e.edge_type == "async"
                && e.from == "func_produce::pkg/send.go"
                && e.to == "func_consume::pkg/recv.go"
        }),
        "async edge via same-package global in another file lost: {:?}",
        graph.edges
    );
}
