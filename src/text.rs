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
    Snapshot(Option<String>),
}

enum Piece {
    Text(Identity, Index, Update),
    Literal(String),
}

pub struct Transcript<F> {
    aliases: HashMap<Index, String>,
    parts: HashMap<(Identity, Index), Segment>,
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
        self.identify(&item);
        let identity = match (item.id, item.index) {
            (Some(id), _) => Identity::Item(id),
            (None, Some(index)) => Identity::Index(index),
            (None, None) => Identity::Unnamed,
        };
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

    fn unresolved(&self, key: &Identity) -> bool {
        match key {
            Identity::Index(index) => !self.aliases.contains_key(index),
            Identity::Item(id) => !self.aliases.values().any(|known| known == id),
            Identity::Unnamed => false,
        }
    }

    fn ambiguous(&self, key: &Identity, content: &Index, update: &Update) -> bool {
        if !self.unresolved(key) {
            return false;
        }
        match update {
            Update::Snapshot(text) if text.as_deref().is_none_or(str::is_empty) => return false,
            Update::Delta(_)
                if self
                    .parts
                    .get(&(key.clone(), content.clone()))
                    .is_some_and(|s| s.done) =>
            {
                return false;
            }
            _ => {}
        }
        self.parts.iter().any(|((other, n), segment)| {
            n == content
                && matches!(
                    (key, other),
                    (Identity::Item(_), Identity::Index(_))
                        | (Identity::Index(_), Identity::Item(_))
                )
                && self.unresolved(other)
                && match update {
                    Update::Delta(_) => segment.done,
                    Update::Snapshot(_) => !segment.chunks.is_empty(),
                }
        })
    }

    fn identify(&mut self, location: &TextItem) {
        let (Some(index), Some(id)) = (&location.index, &location.id) else {
            return;
        };
        if self.aliases.contains_key(index) {
            return;
        }
        self.aliases.insert(index.clone(), id.clone());
        let index_key = Identity::Index(index.clone());
        let moved: Vec<_> = self
            .parts
            .keys()
            .filter(|(k, _)| *k == index_key)
            .cloned()
            .collect();
        for key in moved {
            let from = self.parts.remove(&key).unwrap();
            let target = self
                .parts
                .entry((Identity::Item(id.clone()), key.1))
                .or_default();
            target.chunks.extend(from.chunks);
            target.chunks.sort_unstable_by_key(|(order, _)| *order);
            target.done |= from.done;
        }
    }

    fn write(&mut self, piece: Piece) -> Result<(), String> {
        let (location, content, update) = match piece {
            Piece::Literal(text) => return (self.emit)(&text),
            Piece::Text(location, content, update) => (location, content, update),
        };
        let identity = match location {
            Identity::Index(index) => self
                .aliases
                .get(&index)
                .cloned()
                .map(Identity::Item)
                .unwrap_or(Identity::Index(index)),
            key => key,
        };
        let segment = self.parts.entry((identity, content)).or_default();
        let suffix = match update {
            Update::Delta(_) if segment.done => return Ok(()),
            Update::Delta(text) => text,
            Update::Snapshot(text) => {
                segment.done = true;
                let Some(text) = text else {
                    return Ok(());
                };
                let mut rest = text.as_str();
                for (_, chunk) in &segment.chunks {
                    let Some(next) = rest.strip_prefix(chunk) else {
                        return Ok(());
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
