use crate::{
    event::{Event, Fetch, Item, Message, Search, decode},
    report::Report,
    text::{Index, TextItem, Transcript, Update},
};

pub struct Answer<F> {
    transcript: Transcript<F>,
    report: Report,
    completed: bool,
    reasoning: bool,
    show_thinking: bool,
}

impl<F: FnMut(&str) -> Result<(), String>> Answer<F> {
    pub fn new(show_thinking: bool, emit: F) -> Self {
        Self {
            transcript: Transcript::new(emit),
            report: Report::default(),
            completed: false,
            reasoning: false,
            show_thinking,
        }
    }

    fn thought(&mut self, thought: Option<&str>) -> Result<(), String> {
        if self.show_thinking
            && let Some(text) = thought.filter(|s| !s.is_empty())
        {
            self.transcript.literal(text)?;
        }
        Ok(())
    }

    fn close_reasoning(&mut self) -> Result<(), String> {
        if self.reasoning {
            self.thought(Some("</think>"))?;
            self.reasoning = false;
        }
        Ok(())
    }

    pub fn accept(&mut self, event: Event) -> Result<(), String> {
        match event.kind.as_str() {
            "response.output_text.delta" | "response.output_text.done" => {
                let mut updates = Vec::new();
                let content = event.content_index.unwrap_or_default();
                if event.kind == "response.output_text.done" {
                    updates.push((content, Update::Snapshot(event.text)));
                } else if let Some(text) = event.delta.filter(|text| !text.is_empty()) {
                    updates.push((content, Update::Delta(text)));
                }
                self.transcript.text(TextItem {
                    id: event.item_id,
                    index: event.output_index,
                    updates,
                })?;
            }
            "response.output_item.done" => {
                if let Some(item) = event.item {
                    let text = self.item(item, event.output_index)?;
                    self.transcript.text(text)?;
                }
            }
            "response.reasoning.started" => {
                self.close_reasoning()?;
                self.reasoning = true;
                self.thought(Some("<think>"))?;
                self.thought(event.thought.as_deref())?;
            }
            "response.reasoning.search_queries"
            | "response.reasoning.fetch_url_queries"
            | "response.reasoning.search_results"
            | "response.reasoning.fetch_url_results"
            | "response.reasoning.stopped" => {
                if self.reasoning {
                    self.thought(event.thought.as_deref())?;
                }
                match event.kind.as_str() {
                    "response.reasoning.search_queries" => self
                        .report
                        .queries
                        .extend(event.queries.unwrap_or_default()),
                    "response.reasoning.search_results" => self.report.search(event.results),
                    "response.reasoning.fetch_url_results" => self.report.pages(event.contents),
                    "response.reasoning.stopped" => self.close_reasoning()?,
                    _ => {}
                }
            }
            "response.failed" => {
                return Err(event
                    .error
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
                let message: Message = decode(&item.fields)?;
                for (n, part) in message.content.unwrap_or_default().into_iter().enumerate() {
                    if part.kind == "output_text" {
                        updates.push((n.into(), Update::Snapshot(part.text)));
                    }
                    for annotation in part.annotations.into_iter().flatten() {
                        self.report.annotate(annotation);
                    }
                }
            }
            "search_results" => {
                let search: Search = decode(&item.fields)?;
                self.report
                    .queries
                    .extend(search.queries.unwrap_or_default());
                self.report.search(search.results);
            }
            "fetch_url_results" => self.report.pages(decode::<Fetch>(&item.fields)?.contents),
            _ => {}
        }
        Ok(TextItem {
            id: item.id,
            index,
            updates,
        })
    }

    pub fn finish(mut self, input: Result<(), String>) -> Result<Report, String> {
        self.transcript.complete([])?;
        input?;
        if !self.completed {
            return Err("The Perplexity API ended the response before it completed".into());
        }
        self.close_reasoning()?;
        Ok(self.report)
    }
}
