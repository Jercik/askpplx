pub struct Model(Selection);

enum Selection {
    Preset(&'static str),
    Id(String),
}

const MEDIUM: &str = "medium";

impl Model {
    pub const DEFAULT: &str = MEDIUM;
    pub const PRESETS: [&str; 5] = ["fast", "low", MEDIUM, "high", "xhigh"];

    pub fn parse(name: String) -> Option<Self> {
        if name.trim().is_empty() {
            return None;
        }
        let choice = Self::PRESETS
            .into_iter()
            .find(|&preset| preset == name)
            .map_or_else(|| Selection::Id(name), Selection::Preset);
        Some(Self(choice))
    }

    pub fn field(&self) -> (&'static str, &str) {
        match &self.0 {
            Selection::Preset(name) => ("preset", name),
            Selection::Id(id) => ("model", id),
        }
    }
}

impl Default for Model {
    fn default() -> Self {
        Self(Selection::Preset(Self::DEFAULT))
    }
}
