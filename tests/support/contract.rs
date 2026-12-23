//! The vendored `api/token-v1.json`, used to check both directions: what the CLI
//! sends and what the fixtures answer.

use std::collections::BTreeSet;

use serde_json::{Value, json};

const SPEC: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/api/token-v1.json"));

pub struct Contract {
    spec: Value,
}

struct Operation<'a> {
    definition: &'a Value,
    path_values: Vec<(String, String)>,
}

impl Contract {
    pub fn load() -> Self {
        Self {
            spec: serde_json::from_str(SPEC).expect("api/token-v1.json is JSON"),
        }
    }

    pub fn schema(&self, name: &str) -> &Value {
        &self.spec["components"]["schemas"][name]
    }

    fn resolve<'a>(&'a self, value: &'a Value) -> &'a Value {
        match value["$ref"].as_str() {
            Some(reference) => self
                .spec
                .pointer(reference.trim_start_matches('#'))
                .unwrap_or_else(|| panic!("{reference} is not in the spec")),
            None => value,
        }
    }

    /// The operation whose template matches a path relative to `/api/token/v1`.
    fn operation(&self, method: &str, path: &str) -> Option<Operation<'_>> {
        let paths = self.spec["paths"].as_object()?;
        let actual: Vec<_> = path.trim_start_matches('/').split('/').collect();
        paths.iter().find_map(|(template, methods)| {
            let expected: Vec<_> = template.trim_start_matches('/').split('/').collect();
            if expected.len() != actual.len() {
                return None;
            }
            let mut path_values = Vec::new();
            for (part, value) in expected.iter().zip(&actual) {
                match part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
                    Some(name) => path_values.push((name.to_owned(), (*value).to_owned())),
                    None if part == value => {}
                    None => return None,
                }
            }
            let definition = methods.get(method.to_lowercase())?;
            Some(Operation {
                definition,
                path_values,
            })
        })
    }

    /// Checks `instance` against a schema of the spec, formats included.
    fn check(&self, what: &str, schema: &Value, instance: &Value) -> Vec<String> {
        // `#/components/...` references resolve because the components are part
        // of the document.
        let document = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "allOf": [schema],
            "components": self.spec["components"],
        });
        let validator = jsonschema::options()
            .should_validate_formats(true)
            .build(&document)
            .expect("the spec's schemas are valid");
        validator
            .iter_errors(instance)
            .map(|error| format!("{what}: {error} at {}", error.instance_path()))
            .collect()
    }

    fn check_parameter(&self, name: &str, schema: &Value, raw: &str) -> Vec<String> {
        let types = self.resolve(schema)["type"].clone();
        let instance = match types.as_str() {
            Some("integer") => raw.parse::<i64>().map_or_else(|_| raw.into(), Value::from),
            Some("boolean") => raw.parse::<bool>().map_or_else(|_| raw.into(), Value::from),
            _ => Value::from(raw),
        };
        self.check(&format!("parameter {name}"), schema, &instance)
    }

    pub fn check_request(
        &self,
        method: &str,
        path: &str,
        query: &[(String, String)],
        header_names: &BTreeSet<String>,
        body: &[u8],
    ) -> Vec<String> {
        let Some(operation) = self.operation(method, path) else {
            return vec![format!("{method} {path} is not in the contract")];
        };
        let mut problems = Vec::new();
        let parameters: Vec<&Value> = operation.definition["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|parameter| self.resolve(parameter))
            .collect();
        let find = |place: &str, name: &str| {
            parameters.iter().find(|parameter| {
                parameter["in"] == place
                    && parameter["name"]
                        .as_str()
                        .is_some_and(|known| known.eq_ignore_ascii_case(name))
            })
        };
        for (place, values) in [("path", &operation.path_values[..]), ("query", query)] {
            for (name, value) in values {
                match find(place, name) {
                    Some(parameter) => {
                        problems.extend(self.check_parameter(name, &parameter["schema"], value));
                    }
                    None => problems.push(format!("{place} parameter {name} is not known")),
                }
            }
        }
        if header_names.contains("idempotency-key") && find("header", "Idempotency-Key").is_none() {
            problems.push(format!("{method} {path} takes no Idempotency-Key"));
        }
        let body_schema = operation
            .definition
            .get("requestBody")
            .map(|body| &self.resolve(body)["content"]["application/json"]["schema"]);
        match (body_schema, body.is_empty()) {
            (Some(schema), false) => match serde_json::from_slice::<Value>(body) {
                Ok(instance) => {
                    problems.extend(self.check("request body", schema, &instance));
                    let known = &self.resolve(schema)["properties"];
                    for field in instance.as_object().into_iter().flat_map(|o| o.keys()) {
                        if known.get(field).is_none() {
                            problems.push(format!("request field {field} is not known"));
                        }
                    }
                }
                Err(error) => problems.push(format!("request body: {error}")),
            },
            (Some(_), true) => problems.push("the request body is missing".to_owned()),
            (None, false) => problems.push("this operation takes no body".to_owned()),
            (None, true) => {}
        }
        problems
    }

    pub fn check_response(
        &self,
        method: &str,
        path: &str,
        status: u16,
        body: &Value,
    ) -> Vec<String> {
        let Some(operation) = self.operation(method, path) else {
            return vec![format!("{method} {path} is not in the contract")];
        };
        let Some(response) = operation.definition["responses"].get(status.to_string()) else {
            return vec![format!("{method} {path} never answers {status}")];
        };
        let schema = &self.resolve(response)["content"]["application/json"]["schema"];
        if schema.is_null() {
            return if body.is_null() {
                Vec::new()
            } else {
                vec![format!("{status} has no body in the contract")]
            };
        }
        self.check(&format!("{method} {path} {status}"), schema, body)
    }
}
