mod common;

use chausar_kernel::{Code, Effect, ToolSpec};
use chausar_workflows::def::Definition;
use chausar_workflows::validate::{Catalog, Problem, ProblemCode, Severity, Tool, validate};
use common::{Bench, lines, start, tool};
use serde_json::{Value, json};

fn contract(name: &str, input: Value, output: Option<Value>) -> (String, Tool) {
    (
        name.into(),
        Tool {
            exact: true,
            spec: ToolSpec {
                name: name.into(),
                title: name.into(),
                description: String::new(),
                effect: Effect::Read,
                agent: true,
                input_schema: input,
                output_schema: output,
                idempotent: false,
                timeout_secs: 120,
            },
        },
    )
}

fn check(inputs: Value, source: Option<Value>, input: Value, schema: Value) -> Vec<Problem> {
    let mut nodes = vec![start()];
    let edges = if source.is_some() {
        nodes.push(tool("source", "shop.source", json!({})));
        lines("start>source,source>use_it")
    } else {
        lines("start>use_it")
    };
    nodes.push(tool("use_it", "shop.accept", input));
    let def: Definition =
        serde_json::from_value(json!({"nodes": nodes, "edges": edges, "inputs": inputs})).unwrap();
    let cat = Catalog {
        tools: [contract("shop.source", json!(true), source), contract("shop.accept", schema, None)].into(),
        ..Catalog::default()
    };
    validate(&def, &cat)
}

fn errors(problems: &[Problem]) -> Vec<(&str, ProblemCode)> {
    problems
        .iter()
        .filter(|p| p.severity == Severity::Error)
        .map(|p| (p.field.as_deref().unwrap(), p.code))
        .collect()
}

#[test]
fn nested_objects_and_lists_identify_the_input_and_index() {
    let problems = check(
        json!([{"id": "words", "kind": "list", "required": true}]),
        None,
        json!({"batch": [{"count": "4"}, {"count": "{{ trigger.words }}"}, {}]}),
        json!({
            "type": "object", "required": ["batch"], "properties": {"batch": {
                "type": "array", "items": {"$ref": "#/$defs/Row"}
            }},
            "$defs": {"Row": {"type": "object", "required": ["count"], "properties": {
                "count": {"type": "integer"}
            }}}
        }),
    );
    assert_eq!(
        errors(&problems),
        [("input.batch.1.count", ProblemCode::WrongType), ("input.batch.2.count", ProblemCode::MissingInput),],
        "{problems:?}"
    );
}

#[test]
fn schema_alternatives_keep_requirements_and_nil_values_separate() {
    let schema = json!({"type": "object", "required": ["mode"], "properties": {
        "mode": {"anyOf": [{"type": "string", "enum": ["keep"]}, {"type": "null"}]},
        "target": {"oneOf": [
            {"type": "object", "required": ["file"], "properties": {"file": {"type": "string"}}},
            {"type": "object", "required": ["number"], "properties": {"number": {"type": "integer"}}}
        ]},
        "optional_count": {"type": "integer"}
    }});
    for input in [
        json!({"mode": null, "target": {"file": "report"}}),
        json!({"mode": "{{ 'keep' }}", "target": {"number": "12"}}),
    ] {
        let problems = check(json!([]), None, input, schema.clone());
        assert!(problems.is_empty(), "{problems:?}");
    }
    for (input, expected) in [
        (json!({}), ("input.mode", ProblemCode::MissingInput)),
        (json!({"mode": "{{ 'other' }}"}), ("input.mode", ProblemCode::WrongType)),
        (json!({"mode": null, "optional_count": null}), ("input.optional_count", ProblemCode::WrongType)),
        (json!({"mode": null, "optional_count": 3.5}), ("input.optional_count", ProblemCode::WrongType)),
    ] {
        let problems = check(json!([]), None, input, schema.clone());
        assert_eq!(errors(&problems), [expected], "{problems:?}");
    }
}

#[test]
fn computed_results_are_checked_and_unknown_or_coercible_data_is_deferred() {
    let problems = check(
        json!([
            {"id": "count", "kind": "integer", "required": true},
            {"id": "note", "kind": "text"},
            {"id": "words", "kind": "list"}
        ]),
        Some(json!({"type": "object", "properties": {"loose": true}})),
        json!({
            "bad": "{{ trigger.count + 1 }}",
            "batch": "{{ [{'count': trigger.count}, {'count': [trigger.count]}] }}",
            "bad_fallback": "{{ trigger.words | d ([]) }}",
            "as_text": "{{ trigger.count }}",
            "as_number": "{{ trigger.note | d('2') }}",
            "coerced": "{{ ' 6 ' }}",
            "dynamic": "{{ nodes.source.output.loose.subfield }}",
            "nullable": "{{ trigger.note }}",
            "expression": "literal argument",
            "rendered": "Count is {{ trigger.count }}",
            "choice": "{{ [trigger.count] if trigger.count > 0 else nodes.source.output.loose }}"
        }),
        json!({"type": "object", "properties": {
            "bad": {"type": "boolean"},
            "bad_fallback": {"type": ["integer", "null"]},
            "batch": {"type": "array", "items": {"type": "object", "properties": {"count": {"type": "integer"}}}},
            "as_text": {"type": "string"}, "as_number": {"type": "integer"}, "coerced": {"type": "integer"},
            "dynamic": {"type": "integer"}, "nullable": {"type": ["string", "null"]}, "choice": {"type": "object"},
            "expression": {"type": "string"}, "rendered": {"type": "object"}
        }}),
    );
    assert_eq!(
        errors(&problems),
        [
            ("input.bad", ProblemCode::WrongType),
            ("input.bad_fallback", ProblemCode::WrongType),
            ("input.batch.1.count", ProblemCode::WrongType),
            ("input.rendered", ProblemCode::WrongType),
        ],
        "{problems:?}"
    );
}

#[test]
fn typed_output_checks_required_fields_without_assuming_open_branches_are_closed() {
    let schema = json!({"type": "object", "properties": {
        "row": {"type": "object", "required": ["active"], "properties": {"active": {"type": "boolean"}}},
        "open_value": {"type": "integer"}
    }});
    let source = json!({"type": "object", "properties": {
        "rows": {"type": "array", "items": {"type": "object", "required": ["active"], "properties": {
            "active": {"type": "array"}
        }}},
        "maybe_open": {"anyOf": [
            {"type": "object", "properties": {"value": {"type": "array"}}},
            {"type": "object", "additionalProperties": true}
        ]}
    }});
    let problems = check(
        json!([]),
        Some(source),
        json!({
            "row": "{{ nodes.source.output.rows[0] }}",
            "open_value": "{{ nodes.source.output.maybe_open.value }}"
        }),
        schema,
    );
    assert_eq!(errors(&problems), [("input.row.active", ProblemCode::WrongType)], "{problems:?}");
}

#[tokio::test]
async fn named_wrapper_uses_the_destination_schema_and_runtime_conversions() {
    let b = Bench::new().await;
    let mut def = json!({
        "settings": {"values": {"note_tool": "shop.note"}},
        "nodes": [start(), tool("call", "tools.call", json!({"name": "tools.call", "input": {
            "name": "{{ settings.note_tool }}", "input": {"text": "{{ [1, 2] }}"}
        }}))],
        "edges": lines("start>call")
    });
    let validated = b.op("workflows.validate", json!({"definition": def})).await;
    assert_eq!(validated["ok"], false, "{validated}");
    assert_eq!(validated["problems"][0]["field"], "input.input.input.text", "{validated}");
    let saved = b.op("workflows.save", json!({"definition": def})).await;
    let err = b
        .owner()
        .call("workflows.publish", json!({"id": saved["id"], "hash": saved["hash"]}))
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::InvalidInput);

    def["nodes"][1]["config"]["input"]["input"]["input"]["text"] = json!("{{ 21 * 2 }}");
    let id = b.live(def).await;
    let run = b.op("workflows.run", json!({"id": id})).await;
    let finished = b.until(run["id"].as_str().unwrap(), &["done", "failed"]).await;
    assert_eq!(finished["state"], "done", "{finished}");
    assert_eq!(b.sql("SELECT text FROM shop_notes"), ["42"]);
    b.k.shutdown().await;
}
