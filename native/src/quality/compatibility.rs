//! Reference outputs from the original dictionary, formatting and provider
//! tests. Only synthetic utterances are used here. No Python at test time.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    #[serde(default)]
    language: String,
    #[serde(default)]
    replacements: Rules,
    #[serde(default)]
    preview_key: Option<String>,
    #[serde(default, alias = "raw")]
    text: String,
    #[serde(default)]
    result: String,
}

#[derive(Deserialize)]
struct Example {
    name: String,
    parameters: Case,
    output: serde_json::Value,
}

#[test]
fn legacy_formatting_examples() {
    let cases: Vec<Example> =
        serde_json::from_str(include_str!("../../tests/fixtures/formatting.json")).unwrap();
    let mut differences = Vec::new();
    for (i, example) in cases.into_iter().enumerate() {
        let p = example.parameters;
        let mut expected = example.output;
        let text = p.text.as_str();
        let actual = match example.name.as_str() {
            "spoken_formatting" => commands(text, &p.language).into(),
            "format_spoken_list" => spoken_list(text, &p.language).into(),
            "offline_cleanup" => offline(text, &p.language, &p.replacements).into(),
            "replace_phrases" => {
                serde_json::to_value(replace(text, &p.replacements, p.preview_key.as_deref()))
                    .unwrap()
            }
            "preserves_dictated_layout" => preserves_layout(text, &p.result).into(),
            "validate_cleanup" => {
                expected = expected[1].take();
                let candidate = if text.trim() == text {
                    p.result.trim()
                } else {
                    &p.result
                };
                validate(text, candidate, false).into()
            }
            _ => panic!("unknown example"),
        };
        if actual != expected {
            differences.push(format!("{i} {} got {actual}", example.name));
        }
    }
    assert!(
        differences.is_empty(),
        "{}\n{}",
        differences.len(),
        differences.join("\n")
    );
}
