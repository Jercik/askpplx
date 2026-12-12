use std::collections::{HashMap, VecDeque};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(from = "f64")]
pub struct Index(u64);

impl From<f64> for Index {
    fn from(value: f64) -> Self {
        Self(if value == 0.0 { 0 } else { value.to_bits() })
    }
}

impl From<usize> for Index {
    fn from(value: usize) -> Self {
        Self::from(value as f64)
    }
}

#[derive(Clone, Hash, Eq, PartialEq)]
enum Identity {
    Item(String),
    Index(Index),
    Unnamed,
}

#[derive(Default)]
struct Segment {
    chunks: Vec<(usize, String)>,
    done: bool,
}

pub struct TextItem {
    pub id: Option<String>,
    pub index: Option<Index>,
    pub updates: Vec<(Index, Update)>,
}

pub enum Update {
    Delta(String),
    Snapshot(String),
}

enum Piece {
    Text(Identity, Index, Update),
    Literal(String),
}

pub struct Transcript<F> {
    aliases: HashMap<Index, String>,
    parts: HashMap<Identity, HashMap<Index, Segment>>,
    order: usize,
    pending: VecDeque<Piece>,
    emit: F,
}

impl<F: FnMut(&str) -> Result<(), String>> Transcript<F> {
    pub fn new(emit: F) -> Self {
        Self {
            aliases: HashMap::new(),
            parts: HashMap::new(),
            order: 0,
            pending: VecDeque::new(),
            emit,
        }
    }

    fn enqueue(&mut self, item: TextItem) {
        let identity = self.register_item(item.id, item.index);
        for (content, update) in item.updates {
            self.pending
                .push_back(Piece::Text(identity.clone(), content, update));
        }
    }

    pub fn text(&mut self, item: TextItem) -> Result<(), String> {
        self.enqueue(item);
        self.resume()
    }

    pub fn literal(&mut self, text: &str) -> Result<(), String> {
        self.pending.push_back(Piece::Literal(text.to_owned()));
        self.resume()
    }

    pub fn complete(&mut self, items: impl IntoIterator<Item = TextItem>) -> Result<(), String> {
        for item in items {
            self.enqueue(item);
        }
        while let Some(piece) = self.pending.pop_front() {
            self.write(piece)?;
        }
        Ok(())
    }

    fn resume(&mut self) -> Result<(), String> {
        while let Some(piece) = self.pending.front() {
            // A snapshot can repeat an indexed prefix; a delta can arrive after an id-only completion.
            if let Piece::Text(key, content, update) = piece
                && self.ambiguous(key, content, update)
            {
                break;
            }
            let piece = self.pending.pop_front().unwrap();
            self.write(piece)?;
        }
        Ok(())
    }

    fn register_item(&mut self, id: Option<String>, index: Option<Index>) -> Identity {
        let Some(index) = index else {
            return id.map(Identity::Item).unwrap_or(Identity::Unnamed);
        };
        if let Some(known) = self.aliases.get(&index) {
            return Identity::Item(id.unwrap_or_else(|| known.clone()));
        }
        let indexed = Identity::Index(index.clone());
        let Some(id) = id else {
            return indexed;
        };
        self.aliases.insert(index, id.clone());
        let named = Identity::Item(id);
        self.merge_indexed_text(indexed, &named);
        named
    }

    fn merge_indexed_text(&mut self, indexed: Identity, named: &Identity) {
        for piece in &mut self.pending {
            if let Piece::Text(key, _, _) = piece
                && *key == indexed
            {
                *key = named.clone();
            }
        }
        if let Some(parts) = self.parts.remove(&indexed) {
            let message = self.parts.entry(named.clone()).or_default();
            for (content, from) in parts {
                let target = message.entry(content).or_default();
                target.chunks.extend(from.chunks);
                target.chunks.sort_unstable_by_key(|(order, _)| *order);
                target.done |= from.done;
            }
        }
    }

    fn ambiguous(&self, key: &Identity, content: &Index, update: &Update) -> bool {
        let unlinked = |id: &String| !self.aliases.values().any(|known| known == id);
        let mut candidates = self.parts.iter().filter_map(|(other, parts)| {
            let id = match (key, other) {
                (Identity::Index(_), Identity::Item(id))
                | (Identity::Item(id), Identity::Index(_)) => id,
                _ => return None,
            };
            if !unlinked(id) {
                return None;
            }
            parts.get(content)
        });

        match update {
            Update::Snapshot(text) => {
                !text.is_empty() && candidates.any(|part| !part.chunks.is_empty())
            }
            Update::Delta(_) => {
                let closed = self
                    .parts
                    .get(key)
                    .and_then(|parts| parts.get(content))
                    .is_some_and(|part| part.done);
                !closed && candidates.any(|part| part.done)
            }
        }
    }

    fn write(&mut self, piece: Piece) -> Result<(), String> {
        let (location, content, update) = match piece {
            Piece::Literal(text) => return (self.emit)(&text),
            Piece::Text(location, content, update) => (location, content, update),
        };
        let segment = self
            .parts
            .entry(location)
            .or_default()
            .entry(content)
            .or_default();
        let suffix = match update {
            Update::Delta(_) if segment.done => return Ok(()),
            Update::Delta(text) => text,
            Update::Snapshot(text) => {
                segment.done = true;
                let mut rest = text.as_str();
                for (_, chunk) in &segment.chunks {
                    let Some(next) = rest.strip_prefix(chunk) else {
                        if chunk.starts_with(rest) {
                            return Ok(());
                        }
                        self.pending.clear();
                        return Err("The Perplexity API returned conflicting text for the same answer segment".into());
                    };
                    rest = next;
                }
                if rest.is_empty() {
                    return Ok(());
                }
                rest.to_owned()
            }
        };
        (self.emit)(&suffix)?;
        segment.chunks.push((self.order, suffix));
        self.order += 1;
        Ok(())
    }
}
