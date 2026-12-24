use crate::event::{Annotation, Page, SearchResult, Usage};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    #[serde(rename = "type")]
    kind: &'static str,
    source_type: &'static str,
    id: String,
    url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_metadata: Option<Value>,
}

impl Source {
    fn new(url: String, title: Option<String>) -> Self {
        Self {
            kind: "source",
            source_type: "url",
            id: url.clone(),
            url,
            title,
            provider_metadata: None,
        }
    }
}

#[derive(Default)]
pub struct Report {
    numbered: IndexMap<String, Source>,
    unnumbered: IndexMap<String, Source>,
    queries: IndexSet<String>,
    pub usage: Option<Usage>,
    pub incomplete: Option<String>,
}

impl Report {
    pub fn annotate(&mut self, annotation: Annotation) {
        if let Some(url) = annotation.url {
            self.unnumbered
                .entry(url.clone())
                .or_insert_with(|| Source::new(url, annotation.title));
        }
    }

    pub fn pages(&mut self, pages: Option<Vec<Page>>) {
        for page in pages.into_iter().flatten() {
            let mut source = Source::new(page.url, Some(page.title));
            source.provider_metadata = Some(json!({"perplexity":{"snippet":page.snippet}}));
            self.unnumbered.entry(source.url.clone()).or_insert(source);
        }
    }

    pub fn search(&mut self, queries: Option<Vec<String>>, results: Option<Vec<SearchResult>>) {
        self.queries.extend(queries.unwrap_or_default());
        for result in results.into_iter().flatten() {
            let mut source = Source::new(result.url, Some(result.title));
            source.provider_metadata = Some(json!({"perplexity":{
                "resultId":result.id,"snippet":result.snippet,"date":result.date,
                "lastUpdated":result.last_updated,"source":result.source
            }}));
            if let Some(number) = result.id {
                source.id = crate::js_json::number(&number);
                self.numbered.entry(source.id.clone()).or_insert(source);
            } else {
                self.unnumbered.entry(source.url.clone()).or_insert(source);
            }
        }
    }

    fn sources(&self) -> impl Iterator<Item = (Option<&String>, &Source)> {
        let urls: HashSet<_> = self.numbered.values().map(|s| &s.url).collect();
        self.numbered.iter().map(|(n, s)| (Some(n), s)).chain(
            self.unnumbered
                .values()
                .filter(move |s| !urls.contains(&s.url))
                .map(|s| (None, s)),
        )
    }

    pub fn citations(&self) -> String {
        let mut out = String::new();
        for (number, source) in self.sources() {
            if out.is_empty() {
                out.push_str("\n\nSources:");
            }
            match number {
                Some(n) => out.push_str(&format!("\n[{n}] ")),
                None => out.push_str("\n- "),
            }
            out.push_str(&source.url);
        }
        out
    }

    pub fn json(&self, text: &str) -> String {
        let calls = self
            .usage
            .as_ref()
            .and_then(|u| u.tool_calls_details.as_ref());
        let search_count = calls.map(|tools| {
            tools
                .iter()
                .filter(|(k, _)| k.contains("search"))
                .filter_map(|(_, v)| v.invocation.as_ref()?.as_f64())
                .sum::<f64>()
        });
        let tools = calls.map(|tools| {
            tools
                .iter()
                .map(|(name, tool)| (name.clone(), json!({"invocation":tool.invocation})))
                .collect::<serde_json::Map<_, _>>()
        });
        let cost = self.usage.as_ref().and_then(|u| u.cost.as_ref()).map(|cost| json!({
            "inputTokensCost":cost.input_cost,"outputTokensCost":cost.output_cost,"requestCost":null,
            "totalCost":cost.total_cost,"currency":cost.currency,"cacheCreationCost":cost.cache_creation_cost,
            "cacheReadCost":cost.cache_read_cost,"toolCallsCost":cost.tool_calls_cost
        }));
        let mut result = json!({
            "text":text,
            "sources":self.sources().map(|(_,source)|source).collect::<Vec<_>>(),
            "usage":tokens(self.usage.as_ref()),
            "providerMetadata":{"perplexity":{
                "usage":{"citationTokens":null,"numSearchQueries":search_count},
                "images":null,"searchQueries":(!self.queries.is_empty()).then_some(&self.queries),
                "cost":cost,"toolCalls":tools
            }}
        });
        if let Some(reason) = &self.incomplete {
            result
                .as_object_mut()
                .expect("the report is a JSON object")
                .insert("incompleteReason".into(), json!(reason));
        }
        serde_json::to_string_pretty(&crate::js_json::Pretty(&result))
            .expect("a JSON value always serializes")
    }
}

fn tokens(usage: Option<&Usage>) -> Value {
    let Some(usage) = usage else {
        return json!({"inputTokenDetails":{},"outputTokenDetails":{}});
    };
    let input = usage.input_tokens_details.as_ref();
    let read = input
        .and_then(|i| i.cache_read_input_tokens.or(i.cached_tokens))
        .unwrap_or_default();
    let write = input
        .and_then(|i| i.cache_creation_input_tokens)
        .unwrap_or_default();
    let reasoning = usage
        .output_tokens_details
        .as_ref()
        .and_then(|d| d.reasoning_tokens)
        .unwrap_or_default();
    json!({
        "inputTokens": usage.input_tokens,
        "inputTokenDetails": {
            "noCacheTokens": (usage.input_tokens - read - write).max(0.0),
            "cacheReadTokens": read,
            "cacheWriteTokens": write
        },
        "outputTokens": usage.output_tokens,
        "outputTokenDetails": {
            "textTokens": (usage.output_tokens - reasoning).max(0.0),
            "reasoningTokens": reasoning
        },
        "totalTokens": usage.input_tokens + usage.output_tokens
    })
}
