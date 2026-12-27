use crate::model::Model;
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
};
use terminal_size::terminal_size_of;

const CONTEXT_SIZES: [&str; 3] = ["low", "medium", "high"];
const DEFAULT_CONTEXT: &str = "high";
const EXPORT_KEY: &str = "export PERPLEXITY_API_KEY='your-api-key'";
const STORE_KEY: &str = "askpplx config --set-api-key 'your-api-key'";
const STDIN_EXAMPLE: &str = r#"cat article.txt | askpplx -S "Summarize this article""#;

pub enum Action {
    Version,
    Help,
    ConfigHelp,
    Set(String),
    Clear,
    Show,
    Path,
    Ask(Query),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Stream,
    Text,
    Json,
}

pub struct Query {
    pub prompt: Option<String>,
    pub model: Model,
    pub context: String,
    pub system: Option<PathBuf>,
    pub system_text: Option<String>,
    pub format: Format,
    pub thinking: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Description {
    Text(&'static str),
    Model,
    Context,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Flag {
    alias: Option<&'static str>,
    description: Description,
    short: Option<&'static str>,
    long: &'static str,
    argument: Option<&'static str>,
}

impl Flag {
    const fn new(
        short: Option<&'static str>,
        long: &'static str,
        argument: Option<&'static str>,
        description: Description,
    ) -> Self {
        Self {
            description,
            alias: None,
            short,
            long,
            argument,
        }
    }

    fn description(self) -> String {
        match self.description {
            Description::Text(text) => text.into(),
            Description::Model => format!(
                "Perplexity Agent API preset ({}) or model ID (default: \"{}\")",
                Model::PRESETS.join(", "),
                Model::DEFAULT
            ),
            Description::Context => format!(
                "Search context size (choices: {}, default: {DEFAULT_CONTEXT})",
                CONTEXT_SIZES.join(", ")
            ),
        }
    }

    fn error(self, reason: &str) -> String {
        let command = if CONFIG.contains(&self) {
            Command::Config
        } else {
            Command::Root
        };
        command.usage(&format!("error: option '{}' {reason}", self.label()))
    }

    fn label(self) -> String {
        let mut label = String::new();
        if let Some(short) = self.short {
            label.push_str(short);
            label.push_str(", ");
        }
        label.push_str(self.long);
        if let Some(value) = self.argument {
            label.push(' ');
            label.push_str(value);
        }
        label
    }

    fn matches(self, word: &OsStr) -> bool {
        word == self.long
            || self.alias.is_some_and(|alias| word == alias)
            || self.short.is_some_and(|short| word == short)
    }
}

const VERSION: Flag = Flag::new(
    Some("-V"),
    "--version",
    None,
    Description::Text("Output the version number"),
);
const MODEL: Flag = Flag::new(Some("-m"), "--model", Some("<model>"), Description::Model);
const SYSTEM: Flag = Flag::new(
    Some("-s"),
    "--system",
    Some("<path>"),
    Description::Text("Path to custom system prompt file"),
);
const SYSTEM_TEXT: Flag = Flag::new(
    Some("-S"),
    "--system-text",
    Some("<text>"),
    Description::Text("System prompt text (overrides -s)"),
);
const CONTEXT: Flag = Flag::new(
    Some("-c"),
    "--context",
    Some("<size>"),
    Description::Context,
);
const JSON: Flag = Flag::new(
    None,
    "--json",
    None,
    Description::Text("Write the answer and its metadata as a JSON report"),
);
const THINKING: Flag = Flag::new(
    None,
    "--show-thinking",
    None,
    Description::Text(
        "Show model reasoning in <think> blocks. With --json, these appear in the text field.",
    ),
);
const NO_STREAM: Flag = Flag {
    short: None,
    long: "--no-stream",
    argument: None,
    alias: Some("--no-streaming"),
    description: Description::Text("Disable streaming output"),
};
const HELP: Flag = Flag::new(
    Some("-h"),
    "--help",
    None,
    Description::Text("Display help for command"),
);
const SET: Flag = Flag::new(
    None,
    "--set-api-key",
    Some("<key>"),
    Description::Text("Store Perplexity API key"),
);
const SHOW: Flag = Flag::new(
    None,
    "--show-api-key",
    None,
    Description::Text("Show stored API key (masked)"),
);
const CLEAR: Flag = Flag::new(
    None,
    "--clear-api-key",
    None,
    Description::Text("Remove stored API key"),
);
const PATH: Flag = Flag::new(
    None,
    "--path",
    None,
    Description::Text("Show config file path"),
);
const OPTIONS: &[Flag] = &[
    VERSION,
    MODEL,
    SYSTEM,
    SYSTEM_TEXT,
    CONTEXT,
    JSON,
    THINKING,
    NO_STREAM,
    HELP,
];
const CONFIG: &[Flag] = &[SET, SHOW, CLEAR, PATH, VERSION, HELP];

fn config_actions() -> impl Iterator<Item = Flag> {
    CONFIG
        .iter()
        .copied()
        .filter(|flag| !matches!(*flag, VERSION | HELP))
}

pub fn config_help() -> String {
    let priority = config_actions()
        .map(|flag| flag.long)
        .collect::<Vec<_>>()
        .join(", ");
    let mut output = format!(
        "Usage: askpplx config [options]\n\nRun askpplx config --help on its own for help.\nWith --set-api-key KEY, the next argument is the key even if it is --help or --version.\nWith --set-api-key=KEY, those flags remain options.\n\nWhen used as options, --help and --version skip configuration actions.\nOtherwise, only one action runs, in this order of priority:\n  {priority}.\nEach --set-api-key value must contain a non-whitespace character.\nIf you repeat --set-api-key, the last key wins.\n\nOptions:"
    );
    for &flag in CONFIG {
        output.push_str(&format!("\n  {:<21}{}", flag.label(), flag.description()));
    }
    output
}

pub fn help(masked: Result<Option<String>, ()>) -> String {
    let requires = match masked {
        Err(()) => "Perplexity API key (configuration unavailable)".into(),
        Ok(Some(key)) => format!("Perplexity API key (configured: {key})"),
        Ok(None) => format!(
            "Perplexity API key missing.\nIf PERPLEXITY_API_KEY is empty, unset it to use a stored key.\nTo set a new key, run either command:\n  {EXPORT_KEY}\n  {STORE_KEY}"
        ),
    };
    let width = terminal_size_of(io::stdout()).map_or(80, |(w, _)| usize::from(w.0));
    let mut output = format!(
        "{requires}\n\nUsage: askpplx [options] [prompt]\n       askpplx config [options]\n\n{}\n\nArguments:\n  prompt                    Prompt to send. Omit it when piping or redirecting input.\n\nOptions:\n",
        wrap(env!("CARGO_PKG_DESCRIPTION"), width, 0)
    );
    for &flag in OPTIONS {
        output.push_str(&format!(
            "  {:<26}{}\n",
            flag.label(),
            wrap(&flag.description(), width, 28)
        ));
    }
    output.push_str(&format!(
        r#"
Commands:
  config [options]          Manage stored configuration

Examples:
  # Quick factual lookup in plain text
  askpplx "Node.js LTS version"

  # Summarize local text from stdin (filter style)
  {STDIN_EXAMPLE}

  # List source URLs, including uncited search results
  askpplx "Latest TypeScript release notes" --json | jq -r '.sources[].url' | sort -u

  # Capture only answer text for scripts
  askpplx "What changed in React 19?" --json | jq -r '.text'"#,
    ));
    output
}

fn wrap(text: &str, width: usize, indent: usize) -> String {
    if width < indent + 40 {
        return text.into();
    }
    let mut out = String::new();
    let mut column = indent;
    for word in text.split_whitespace() {
        if column + 1 + word.len() > width {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            column = indent;
        } else if column > indent {
            out.push(' ');
            column += 1;
        }
        out.push_str(word);
        column += word.len();
    }
    out
}

pub fn missing_prompt() -> String {
    Command::Root.usage(&format!("Missing prompt. Try either command:\n  askpplx \"What is new?\"\n  {STDIN_EXAMPLE}\nUse -S to give an instruction when reading from stdin."))
}

pub fn missing_key() -> String {
    format!("Perplexity API key is required\nSet it with: {EXPORT_KEY}\nOr store it: {STORE_KEY}")
}

#[derive(Clone, Copy)]
enum Command {
    Root,
    Config,
}

impl Command {
    fn usage(self, message: &str) -> String {
        let command = match self {
            Self::Root => "askpplx",
            Self::Config => "askpplx config",
        };
        format!("{message}\nRun {command} --help for additional information.")
    }

    fn unknown(self, arg: &str) -> String {
        let mut message = format!("error: unknown option '{arg}'");
        if let Some(word) = arg.strip_prefix("--") {
            let flags = match self {
                Self::Root => OPTIONS,
                Self::Config => CONFIG,
            };
            let mut best = 3;
            let mut matches = Vec::new();
            for option in flags {
                let flag = option.long.trim_start_matches("--");
                if flag.len().abs_diff(word.len()) > 3 {
                    continue;
                }
                let distance = strsim::osa_distance(word, flag);
                if distance > best || distance * 5 >= 3 * word.len().max(flag.len()) {
                    continue;
                }
                if distance < best {
                    matches.clear();
                    best = distance;
                }
                matches.push(option.long);
            }
            matches.sort_unstable();
            match matches.as_slice() {
                [] => {}
                [flag] => {
                    message.push_str(&format!("\n(Did you mean {flag}?)"));
                }
                _ => {
                    message.push_str(&format!("\n(Did you mean one of {}?)", matches.join(", ")));
                }
            }
        }
        self.usage(&message)
    }

    fn excess(self, args: &[String]) -> String {
        let what = match self {
            Self::Config => " for 'config'. Expected 0 arguments",
            Self::Root => ". Expected at most 1 prompt argument",
        };
        self.usage(&format!(
            "error: too many arguments{what} but got {}: {}.",
            args.len(),
            args.join(", ")
        ))
    }
}

fn split_flag<'a>(arg: &'a OsStr, options: &[Flag]) -> Option<(Flag, Option<&'a OsStr>)> {
    for &flag in options {
        if flag.matches(arg) {
            return Some((flag, None));
        }
        if flag.argument.is_some() {
            if let Some(value) = arg
                .as_bytes()
                .strip_prefix(flag.long.as_bytes())
                .and_then(|s| s.strip_prefix(b"="))
            {
                return Some((flag, Some(OsStr::from_bytes(value))));
            }
            if let Some(value) = flag
                .short
                .and_then(|short| arg.as_bytes().strip_prefix(short.as_bytes()))
            {
                return Some((flag, Some(OsStr::from_bytes(value))));
            }
        }
    }
    None
}

fn option_value(
    flag: Flag,
    inline: Option<&OsStr>,
    args: &mut impl Iterator<Item = OsString>,
) -> Result<OsString, String> {
    inline
        .map(OsStr::to_owned)
        .or_else(|| args.next())
        .ok_or_else(|| flag.error("argument missing"))
}

fn text_value(
    flag: Flag,
    inline: Option<&OsStr>,
    args: &mut impl Iterator<Item = OsString>,
) -> Result<String, String> {
    Ok(option_value(flag, inline, args)?
        .to_string_lossy()
        .into_owned())
}

pub fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Action, String> {
    let mut query = Query {
        prompt: None,
        model: Model::default(),
        context: DEFAULT_CONTEXT.into(),
        system: None,
        system_text: None,
        format: Format::Stream,
        thinking: false,
    };
    let mut config = HashMap::new();
    let mut operands = Vec::new();
    let mut invalid = None;
    let mut help = false;
    while let Some(raw) = args.next() {
        let arg = raw.to_string_lossy().into_owned();
        if arg == "--" {
            if !help && invalid.is_none() {
                operands.extend(args.map(|arg| arg.to_string_lossy().into_owned()));
            }
            break;
        }
        let in_config = operands.first().is_some_and(|s| s == "config");
        let local = if in_config { CONFIG } else { &[] };
        match split_flag(&raw, local).or_else(|| split_flag(&raw, OPTIONS)) {
            Some((SET, inline)) => {
                let key = text_value(SET, inline, &mut args)?;
                if key.trim().is_empty() {
                    return Err(
                        SET.error("requires an API key containing a non-whitespace character")
                    );
                }
                config.insert(SET.long, Action::Set(key));
            }
            Some((SHOW, _)) => {
                config.insert(SHOW.long, Action::Show);
            }
            Some((CLEAR, _)) => {
                config.insert(CLEAR.long, Action::Clear);
            }
            Some((PATH, _)) => {
                config.insert(PATH.long, Action::Path);
            }
            Some((HELP, _)) => help = true,
            Some((VERSION, _)) => return Ok(Action::Version),
            Some((MODEL, v)) => {
                let model = text_value(MODEL, v, &mut args)?;
                query.model = Model::parse(model).ok_or_else(|| {
                    MODEL.error(
                        "requires a preset or model ID containing a non-whitespace character",
                    )
                })?;
            }
            Some((SYSTEM, inline)) => {
                query.system = Some(option_value(SYSTEM, inline, &mut args)?.into())
            }
            Some((SYSTEM_TEXT, v)) => {
                query.system_text = Some(text_value(SYSTEM_TEXT, v, &mut args)?)
            }
            Some((CONTEXT, v)) => {
                let size = text_value(CONTEXT, v, &mut args)?;
                if !CONTEXT_SIZES.contains(&size.as_str()) {
                    return Err(CONTEXT.error(&format!(
                        "argument '{size}' is invalid. Allowed choices are {}.",
                        CONTEXT_SIZES.join(", ")
                    )));
                }
                query.context = size;
            }
            Some((JSON, _)) => query.format = Format::Json,
            Some((THINKING, _)) => query.thinking = true,
            Some((NO_STREAM, _)) => {
                if query.format != Format::Json {
                    query.format = Format::Text;
                }
            }
            _ if arg.starts_with('-')
                && arg != "-"
                && !(in_config && arg.parse::<f64>().is_ok()) =>
            {
                invalid.get_or_insert(arg);
            }
            _ if in_config || (!help && invalid.is_none()) => operands.push(arg),
            _ => {}
        }
    }
    let in_config = operands.first().is_some_and(|s| s == "config");
    if help {
        return Ok(if in_config {
            Action::ConfigHelp
        } else {
            Action::Help
        });
    }
    if let Some(flag) = invalid {
        let command = if in_config {
            Command::Config
        } else {
            Command::Root
        };
        return Err(command.unknown(&flag));
    }
    if in_config {
        if let Some((_, extra)) = operands.split_first()
            && !extra.is_empty()
        {
            return Err(Command::Config.excess(extra));
        }
        return config_actions()
            .find_map(|flag| config.remove(flag.long))
            .ok_or_else(config_help);
    }
    if operands.len() > 1 {
        return Err(Command::Root.excess(&operands));
    }
    query.prompt = operands.pop();
    Ok(Action::Ask(query))
}
