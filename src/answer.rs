use crate::{
    event::{Event, Fetch, Item, Message, Search, decode},
    report::Report,
    text::{Index, TextItem, Transcript, Update},
};

#[derive(PartialEq, Eq)]
enum Reasoning {
    Off,
    WaitingForText,
    Open,
}

pub enum StreamEnd {
    Eof,
    Disconnected(String),
}

pub struct Answer<F> {
    transcript: Transcript<F>,
    report: Report,
    completed: bool,
    reasoning: Reasoning,
    show_thinking: bool,
}

impl<F: FnMut(&str) -> Result<(), String>> Answer<F> {
    pub fn new(show_thinking: bool, emit: F) -> Self {
        Self {
            transcript: Transcript::new(emit),
            report: Report::default(),
            completed: false,
            reasoning: Reasoning::Off,
            show_thinking,
        }
    }

    fn thought(&mut self, thought: Option<&str>) -> Result<(), String> {
        if self.reasoning != Reasoning::Off
            && let Some(text) = thought.filter(|s| !s.is_empty())
        {
            if self.reasoning == Reasoning::WaitingForText {
                self.transcript.literal("<think>")?;
                self.reasoning = Reasoning::Open;
            }
            self.transcript.literal(text)?;
        }
        Ok(())
    }

    fn close_reasoning(&mut self) -> Result<(), String> {
        if self.reasoning == Reasoning::Open {
            self.transcript.literal("</think>")?;
        }
        self.reasoning = Reasoning::Off;
        Ok(())
    }

    fn emit_text(&mut self, item: TextItem) -> Result<(), String> {
        if !item.updates.is_empty() {
            self.close_reasoning()?;
        }
        self.transcript.text(item)
    }

    pub fn accept(&mut self, event: Event) -> Result<(), String> {
        match event.kind.as_str() {
            "response.output_text.delta" | "response.output_text.done" => {
                let mut updates = Vec::new();
                let content = event.content_index.unwrap_or_default();
                if event.kind == "response.output_text.done" {
                    updates.push((content, Update::Snapshot(event.text.unwrap_or_default())));
                } else if let Some(text) = event.delta.filter(|text| !text.is_empty()) {
                    updates.push((content, Update::Delta(text)));
                }
                self.emit_text(TextItem {
                    id: event.item_id,
                    index: event.output_index,
                    updates,
                })?;
            }
            "response.output_item.done" => {
                if let Some(item) = event.item {
                    let text = self.item(item, event.output_index)?;
                    self.emit_text(text)?;
                }
            }
            "response.reasoning.started" => {
                self.close_reasoning()?;
                if self.show_thinking {
                    self.reasoning = Reasoning::WaitingForText;
                    self.thought(event.thought.as_deref())?;
                }
            }
            "response.reasoning.search_queries"
            | "response.reasoning.fetch_url_queries"
            | "response.reasoning.search_results"
            | "response.reasoning.fetch_url_results"
            | "response.reasoning.stopped" => {
                self.thought(event.thought.as_deref())?;
                match event.kind.as_str() {
                    "response.reasoning.search_queries" => self.report.search(event.queries, None),
                    "response.reasoning.search_results" => self.report.search(None, event.results),
                    "response.reasoning.fetch_url_results" => self.report.pages(event.contents),
                    "response.reasoning.stopped" => self.close_reasoning()?,
                    _ => {}
                }
            }
            "response.failed" => {
                return Err(event
                    .error
                    .filter(|error| !error.message.trim().is_empty())
                    .map_or_else(|| "Perplexity response failed".into(), |e| e.message));
            }
            "response.completed" | "response.incomplete" => {
                let response = event.response.unwrap_or_default();
                let items = response
                    .output
                    .into_iter()
                    .enumerate()
                    .map(|(index, item)| self.item(item, Some(index.into())))
                    .collect::<Result<Vec<_>, _>>()?;
                self.close_reasoning()?;
                self.transcript.complete(items)?;
                self.report.usage = response.usage;
                if event.kind == "response.incomplete" {
                    self.report.incomplete = Some(
                        response
                            .incomplete_details
                            .map_or_else(|| "unknown reason".into(), |details| details.reason),
                    );
                }
                self.completed = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn item(&mut self, item: Item, index: Option<Index>) -> Result<TextItem, String> {
        let mut updates = Vec::new();
        match item.kind.as_str() {
            "message" => {
                let message: Message = decode(item.fields)?;
                for (n, part) in message.content.unwrap_or_default().into_iter().enumerate() {
                    if part.kind == "output_text" {
                        updates.push((n.into(), Update::Snapshot(part.text.unwrap_or_default())));
                    }
                    for annotation in part.annotations.into_iter().flatten() {
                        self.report.annotate(annotation);
                    }
                }
            }
            "search_results" => {
                let search: Search = decode(item.fields)?;
                self.report.search(search.queries, search.results);
            }
            "fetch_url_results" => self.report.pages(decode::<Fetch>(item.fields)?.contents),
            _ => {}
        }
        Ok(TextItem {
            id: item.id,
            index,
            updates,
        })
    }

    pub fn finish(mut self, end: StreamEnd) -> Result<Report, String> {
        self.transcript.complete([])?;
        if let StreamEnd::Disconnected(error) = end {
            return Err(error);
        }
        if !self.completed {
            return Err("The Perplexity API ended the response before it completed".into());
        }
        self.close_reasoning()?;
        Ok(self.report)
    }
}
