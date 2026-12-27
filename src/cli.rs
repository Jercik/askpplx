use crate::model::Model;
use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
};
use terminal_size::terminal_size_of;

const CONTEXT_SIZES: [&str; 3] = ["low", "medium", "high"];
const DEFAULT_CONTEXT: &str = "high";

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
        usage(
            &format!("error: option '{}' {reason}", self.label()),
            CONFIG.contains(&self),
        )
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
    Description::Text("Include <think> blocks in the answer, including the JSON text field"),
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

pub fn config_help() -> String {
    let mut output =
        "Usage: askpplx config [options]\n\nRun askpplx config --help on its own for help.\nWith --set-api-key KEY, the next argument is the key even if it is --help or --version.\nWith --set-api-key=KEY, those flags remain options.\n\nWhen used as options, --help and --version skip configuration actions.\nOtherwise, only one action runs, in this order of priority:\n  --set-api-key, --show-api-key, --clear-api-key, --path.\nEach --set-api-key value must contain a non-whitespace character.\nIf you repeat --set-api-key, the last key wins.\n\nOptions:".to_owned();
    for &flag in CONFIG {
        output.push_str(&format!("\n  {:<21}{}", flag.label(), flag.description()));
    }
    output
}

pub fn help(masked: Result<Option<String>, ()>) -> String {
    let requires = match masked {
        Err(()) => "Perplexity API key (configuration unavailable)".into(),
        Ok(Some(key)) => format!("Perplexity API key (configured: {key})"),
        Ok(None) => "Perplexity API key missing.\nIf PERPLEXITY_API_KEY is empty, unset it to use a stored key.\nTo set a new key, run either command:\n  export PERPLEXITY_API_KEY='your-api-key'\n  askpplx config --set-api-key 'your-api-key'".into(),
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
    output.push_str(
        r#"
Commands:
  config [options]          Manage stored configuration

Examples:
  # Quick factual lookup in plain text
  askpplx "Node.js LTS version"

  # Summarize local text from stdin (filter style)
  cat article.txt | askpplx -S "Summarize this article"

  # List source URLs, including uncited search results
  askpplx "Latest TypeScript release notes" --json | jq -r '.sources[].url' | sort -u

  # Capture only answer text for scripts
  askpplx "What changed in React 19?" --json | jq -r '.text'"#,
    );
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

pub fn usage(message: &str, config: bool) -> String {
    let command = if config { "askpplx config" } else { "askpplx" };
    format!("{message}\nRun {command} --help for additional information.")
}

fn unknown(arg: &str, config: bool) -> String {
    let mut message = format!("error: unknown option '{arg}'");
    if let Some(word) = arg.strip_prefix("--") {
        let flags = if config { CONFIG } else { OPTIONS };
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
            matches.push(option);
        }
        matches.sort_by_key(|flag| flag.long);
        match matches.as_slice() {
            [] => return usage(&message, config),
            [flag] => {
                message.push_str(&format!("\n(Did you mean {}?)", flag.long));
            }
            _ => {
                let names = matches.iter().map(|flag| flag.long).collect::<Vec<_>>();
                message.push_str(&format!("\n(Did you mean one of {}?)", names.join(", ")));
            }
        }
    }
    usage(&message, config)
}

fn excess(args: &[String], config: bool) -> String {
    let what = if config {
        " for 'config'. Expected 0 arguments"
    } else {
        ". Expected at most 1 prompt argument"
    };
    usage(
        &format!(
            "error: too many arguments{what} but got {}: {}.",
            args.len(),
            args.join(", ")
        ),
        config,
    )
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
    let mut config = ConfigOptions::default();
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
                config.set = Some(key);
            }
            Some((SHOW, _)) => config.show = true,
            Some((CLEAR, _)) => config.clear = true,
            Some((PATH, _)) => config.path = true,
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
        return Err(unknown(&flag, in_config));
    }
    if in_config {
        if let Some((_, extra)) = operands.split_first()
            && !extra.is_empty()
        {
            return Err(excess(extra, true));
        }
        return config.action();
    }
    if operands.len() > 1 {
        return Err(excess(&operands, false));
    }
    query.prompt = operands.pop();
    Ok(Action::Ask(query))
}

#[derive(Default)]
struct ConfigOptions {
    set: Option<String>,
    show: bool,
    clear: bool,
    path: bool,
}

impl ConfigOptions {
    fn action(self) -> Result<Action, String> {
        if let Some(key) = self.set {
            Ok(Action::Set(key))
        } else if self.show {
            Ok(Action::Show)
        } else if self.clear {
            Ok(Action::Clear)
        } else if self.path {
            Ok(Action::Path)
        } else {
            Err(config_help())
        }
    }
}
