//! The JSON Schema of the API's wire types (`schemas/api.schema.json`, ADR 0018).
//!
//! One document with a definition per type under `$defs`. What clients send is described as
//! the server deserializes it; what the server sends is described as it serializes it, so every
//! field of a response is listed as required (an absent value is `null`, never a missing key).

use schemars::generate::{SchemaGenerator, SchemaSettings};
use schemars::{JsonSchema, Schema};
use serde_json::{Map, Value};

use crate::api::{ApiCommand, StatusView};
use crate::feedback::FeedbackCommand;
use crate::folder::{FolderAck, FolderCommand, PlayCommand};
use crate::library::LibraryView;
use crate::session::Ack;

/// Builds the schema document.
///
/// # Errors
///
/// When two types produce different definitions under the same name (a naming clash between
/// the request and response sides).
pub fn api_schema() -> Result<Value, String> {
    let mut defs = Map::new();
    let mut requests = SchemaSettings::draft2020_12()
        .for_deserialize()
        .into_generator();
    add::<ApiCommand>(&mut requests);
    add::<crate::api::StyleCommand>(&mut requests);
    add::<FolderCommand>(&mut requests);
    add::<PlayCommand>(&mut requests);
    add::<FeedbackCommand>(&mut requests);
    add::<crate::licence::LicenceCommand>(&mut requests);
    merge(&mut defs, requests.take_definitions(true))?;

    let mut responses = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator();
    add::<Ack>(&mut responses);
    add::<StatusView>(&mut responses);
    add::<LibraryView>(&mut responses);
    add::<FolderAck>(&mut responses);
    add::<crate::feedback::FeedbackCounts>(&mut responses);
    add::<crate::detail::TrackDetailView>(&mut responses);
    add::<crate::transition_detail::TransitionDetailView>(&mut responses);
    add::<crate::transition_detail::SetLogView>(&mut responses);
    add::<crate::licence::LicenceView>(&mut responses);
    add::<crate::licence::LicenceAck>(&mut responses);
    merge(&mut defs, responses.take_definitions(true))?;

    let mut doc = Map::new();
    doc.insert(
        "$schema".into(),
        "https://json-schema.org/draft/2020-12/schema".into(),
    );
    let name = dj_core::PRODUCT_NAME;
    doc.insert("title".into(), format!("{name} API").into());
    doc.insert(
        "description".into(),
        format!(
            "Wire types of the {name} HTTP and WebSocket API (docs/api.md). Generated from \
             dj-server; do not edit."
        )
        .into(),
    );
    doc.insert("$defs".into(), Value::Object(defs));
    Ok(Value::Object(doc))
}

/// Registers `T` and everything it refers to as definitions.
fn add<T: JsonSchema>(generator: &mut SchemaGenerator) {
    let schema: Schema = generator.subschema_for::<T>();
    // A type that is always inlined (no definition of its own) still gets one, under its name.
    if schema.get("$ref").is_none() {
        generator
            .definitions_mut()
            .insert(T::schema_name().into_owned(), schema.to_value());
    }
}

fn merge(into: &mut Map<String, Value>, from: Map<String, Value>) -> Result<(), String> {
    for (name, def) in from {
        match into.get(&name) {
            Some(existing) if *existing != def => {
                return Err(format!("two different definitions are named {name}"));
            }
            _ => {
                into.insert(name, def);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn committed_api_schema_is_current() {
        let mut json = serde_json::to_string_pretty(&api_schema().unwrap()).unwrap();
        json.push('\n');
        crate::golden::check("schemas/api.schema.json", &json);
    }

    #[test]
    fn every_reference_resolves() {
        let doc = api_schema().unwrap();
        let defs = doc["$defs"].as_object().unwrap();
        let text = doc.to_string();
        for part in text.split("\"$ref\":\"#/$defs/").skip(1) {
            let name = part.split('"').next().unwrap();
            assert!(defs.contains_key(name), "unresolved reference to {name}");
        }
    }

    #[test]
    fn the_documented_command_example_parses() {
        let doc = include_str!("../../../docs/api.md");
        let body = doc
            .split("-d '")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .expect("docs/api.md has a curl example with -d '…'");
        let cmd: ApiCommand = serde_json::from_str(body).unwrap();
        assert_eq!(cmd.caller, "booth");
    }

    #[test]
    fn a_command_is_a_choice_on_kind() {
        let doc = api_schema().unwrap();
        let cmd = &doc["$defs"]["ApiCommand"];
        let choices = cmd["oneOf"].as_array().expect("ApiCommand is a oneOf");
        let kinds: Vec<&str> = choices
            .iter()
            .map(|c| c["properties"]["kind"]["const"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "play_next",
                "play_soon",
                "skip",
                "status",
                "take",
                "veto",
                "technique",
                "style"
            ]
        );
    }

    #[test]
    fn responses_list_every_field_as_required() {
        let doc = api_schema().unwrap();
        for name in [
            "Ack",
            "StatusView",
            "TrackView",
            "TransitionView",
            "MetricsView",
            "PlayingView",
            "RequestView",
            "LibraryView",
            "LibraryTrack",
            "LibraryStatus",
            "FolderAck",
            "LicenceView",
            "LicenceAck",
        ] {
            let def = &doc["$defs"][name];
            let props: Vec<&String> = def["properties"].as_object().unwrap().keys().collect();
            let required: Vec<&str> = def["required"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            for p in props {
                assert!(required.contains(&p.as_str()), "{name}.{p} is not required");
            }
            assert_eq!(def["additionalProperties"], false, "{name}");
        }
    }
}
