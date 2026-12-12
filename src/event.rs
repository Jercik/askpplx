use crate::{json::invalid_type, text::Index};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::{Number, Value};

fn optional<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
pub struct Event {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(rename = "sequence_number")]
    _sequence: Option<Number>,
    pub response: Option<Response>,
    pub item: Option<Item>,
    pub output_index: Option<Index>,
    pub item_id: Option<String>,
    pub content_index: Option<Index>,
    pub delta: Option<String>,
    pub text: Option<String>,
    pub thought: Option<String>,
    pub queries: Option<Vec<String>>,
    pub results: Option<Vec<SearchResult>>,
    pub contents: Option<Vec<Page>>,
    pub error: Option<Failure>,
}

#[derive(Deserialize)]
pub struct Failure {
    // Flattening unknown fields forces map input: derived structs otherwise accept arrays.
    pub message: String,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize, Default)]
pub struct Response {
    pub output: Vec<Item>,
    pub usage: Option<Usage>,
    pub incomplete_details: Option<Incomplete>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Incomplete {
    pub reason: String,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Item {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: Option<String>,
    #[serde(flatten)]
    pub fields: Value,
}

#[derive(Deserialize)]
pub struct Message {
    pub content: Option<Vec<Part>>,
}

#[derive(Deserialize)]
pub struct Part {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, deserialize_with = "optional")]
    pub text: Option<String>,
    pub annotations: Option<Vec<Annotation>>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Annotation {
    #[serde(default, deserialize_with = "optional")]
    pub url: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub title: Option<String>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Search {
    pub queries: Option<Vec<String>>,
    pub results: Option<Vec<SearchResult>>,
}

#[derive(Deserialize)]
pub struct Fetch {
    pub contents: Option<Vec<Page>>,
}

#[derive(Deserialize)]
pub struct SearchResult {
    #[serde(default, deserialize_with = "optional")]
    pub id: Option<Number>,
    pub title: String,
    pub url: String,
    #[serde(default, deserialize_with = "optional")]
    pub snippet: Option<String>,
    pub date: Option<String>,
    pub last_updated: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub source: Option<String>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Page {
    pub title: String,
    pub url: String,
    #[serde(default, deserialize_with = "optional")]
    pub snippet: Option<String>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Usage {
    pub input_tokens: f64,
    pub output_tokens: f64,
    pub input_tokens_details: Option<InputTokens>,
    pub output_tokens_details: Option<OutputTokens>,
    pub tool_calls_details: Option<IndexMap<String, Tool>>,
    pub cost: Option<Cost>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize, Default)]
pub struct InputTokens {
    #[serde(default, deserialize_with = "optional")]
    pub cached_tokens: Option<f64>,
    #[serde(default, deserialize_with = "optional")]
    pub cache_creation_input_tokens: Option<f64>,
    #[serde(default, deserialize_with = "optional")]
    pub cache_read_input_tokens: Option<f64>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct OutputTokens {
    #[serde(default, deserialize_with = "optional")]
    pub reasoning_tokens: Option<f64>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Tool {
    #[serde(default, deserialize_with = "optional")]
    pub invocation: Option<Number>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
pub struct Cost {
    #[serde(default, deserialize_with = "optional")]
    pub currency: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub input_cost: Option<Number>,
    #[serde(default, deserialize_with = "optional")]
    pub output_cost: Option<Number>,
    #[serde(default, deserialize_with = "optional")]
    pub total_cost: Option<Number>,
    pub cache_creation_cost: Option<Number>,
    pub cache_read_cost: Option<Number>,
    pub tool_calls_cost: Option<Number>,
    #[serde(flatten)]
    _extra: serde::de::IgnoredAny,
}

pub fn decode<T: DeserializeOwned>(data: &Value) -> Result<T, String> {
    if !data.is_object() {
        return Err(format!(
            "Unexpected event from the Perplexity API: {}",
            invalid_type("object", Some(data), "")
        ));
    }
    serde_path_to_error::deserialize(data).map_err(|error| {
        use serde_path_to_error::Segment;
        let mut path = String::new();
        let mut at = Some(data);
        for part in error.path() {
            match part {
                Segment::Map { key } => {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(key);
                    at = at.and_then(|v| v.get(key));
                }
                Segment::Seq { index } => {
                    path.push_str(&format!("[{index}]"));
                    at = at.and_then(|v| v.get(index));
                }
                _ => {}
            }
        }
        let message = error.inner().to_string();
        let missing = message
            .strip_prefix("missing field `")
            .and_then(|s| s.strip_suffix('`'));
        if let Some(key) = missing {
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(key);
            at = None;
        }
        let field = path.rsplit('.').next().unwrap_or_default();
        let expected = match field {
            "input_tokens"
            | "output_tokens"
            | "output_index"
            | "sequence_number"
            | "content_index"
            | "invocation"
            | "cached_tokens"
            | "cache_creation_input_tokens"
            | "cache_read_input_tokens"
            | "reasoning_tokens" => "number",
            "results" | "contents" | "output" | "annotations" | "content" | "queries" => "array",
            "id" if path.contains("results[") => "number",
            cost if cost.ends_with("_cost") => "number",
            _ if message.contains("expected struct") || message.contains("expected a map") => {
                "object"
            }
            _ => "string",
        };
        format!(
            "Unexpected event from the Perplexity API: {}",
            invalid_type(expected, at, &path)
        )
    })
}
