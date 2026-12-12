use std::io;
use terminal_size::terminal_size_of;

pub const PRESETS: [&str; 5] = ["fast", "low", "medium", "high", "xhigh"];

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
    pub model: String,
    pub context: String,
    pub system: Option<String>,
    pub system_text: Option<String>,
    pub format: Format,
    pub thinking: bool,
}

pub const CONFIG_HELP: &str = "Usage: askpplx config [options]

Manage stored configuration

Options:
  --set-api-key <key>  Store Perplexity API key
  --show-api-key       Show stored API key (masked)
  --clear-api-key      Remove stored API key
  --path               Show config file path
  -h, --help           display help for command";

const MODEL: &str = "-m, --model <model>";
const SYSTEM: &str = "-s, --system <path>";
const SYSTEM_TEXT: &str = "-S, --system-text <text>";
const CONTEXT: &str = "-c, --context <size>";

pub fn help(masked: Option<String>) -> String {
    let requires = match masked {
        Some(key) => format!("Requires: PERPLEXITY_API_KEY (configured: {key})"),
        None => "Requires:\n  - PERPLEXITY_API_KEY - MISSING! Set PERPLEXITY_API_KEY=<token> or run: askpplx config --set-api-key <token>".into(),
    };
    let width = terminal_size_of(io::stdout()).map_or(80, |(w, _)| usize::from(w.0));
    let mut output = format!(
        "{requires}\n\nUsage: askpplx [options] [command] [prompt]\n\n{}\n\nArguments:\n  prompt                    The prompt to send to Perplexity\n\nOptions:\n",
        wrap(env!("CARGO_PKG_DESCRIPTION"), width, 0)
    );
    let models = format!(
        "Perplexity Agent API preset ({}) or model ID (default: \"medium\")",
        PRESETS.join(", ")
    );
    for (flag, description) in [
        ("-V, --version", "output the version number"),
        (MODEL, models.as_str()),
        (SYSTEM, "Path to custom system prompt file"),
        (SYSTEM_TEXT, "System prompt text (overrides -s)"),
        (
            CONTEXT,
            "Search context size: low, medium, high (choices: \"low\", \"medium\", \"high\", default: \"high\")",
        ),
        (
            "--json",
            "Output full API response as JSON (text, sources, usage)",
        ),
        ("--show-thinking", "Show model thinking/reasoning blocks"),
        ("--no-stream", "Disable streaming output"),
        ("-h, --help", "display help for command"),
    ] {
        output.push_str(&format!("  {flag:<26}{}\n", wrap(description, width, 28)));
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

  # Extract citation URLs for source auditing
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

pub fn usage(message: &str) -> String {
    format!("{message}\n(add --help for additional information)")
}

fn unknown(arg: &str, config: bool) -> String {
    let mut message = format!("error: unknown option '{arg}'");
    if let Some(word) = arg.strip_prefix("--") {
        let mut flags = vec![
            "version",
            "model",
            "system",
            "system-text",
            "context",
            "json",
            "show-thinking",
            "no-stream",
            "help",
        ];
        if config {
            flags.extend(["set-api-key", "show-api-key", "clear-api-key", "path"]);
        }
        let mut best = 3;
        let mut matches = Vec::new();
        for flag in flags {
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
            matches.push(format!("--{flag}"));
        }
        matches.sort();
        match matches.as_slice() {
            [] => {}
            [flag] => message.push_str(&format!("\n(Did you mean {flag}?)")),
            _ => message.push_str(&format!("\n(Did you mean one of {}?)", matches.join(", "))),
        }
    }
    usage(&message)
}

fn excess(args: &[String], config: bool) -> String {
    let what = if config {
        " for 'config'. Expected 0 arguments"
    } else {
        ". Expected 1 argument"
    };
    usage(&format!(
        "error: too many arguments{what} but got {}: {}.",
        args.len(),
        args.join(", ")
    ))
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    if arg.starts_with("--") {
        if let Some((flag, value)) = arg.split_once('=') {
            return (flag, Some(value));
        }
    } else if arg.len() > 2 && matches!(arg.get(..2), Some("-m" | "-s" | "-S" | "-c")) {
        return (&arg[..2], Some(&arg[2..]));
    }
    (arg, None)
}

fn value(
    flag: &str,
    inline: Option<&str>,
    args: &mut impl Iterator<Item = String>,
) -> Result<String, String> {
    inline
        .map(str::to_owned)
        .or_else(|| args.next())
        .ok_or_else(|| usage(&format!("error: option '{flag}' argument missing")))
}

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Action, String> {
    let mut query = Query {
        prompt: None,
        model: "medium".into(),
        context: "high".into(),
        system: None,
        system_text: None,
        format: Format::Stream,
        thinking: false,
    };
    let mut operands = Vec::new();
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        match split_flag(&arg) {
            ("--", None) => {
                if rest.is_empty() {
                    operands.extend(args);
                } else {
                    rest.push(arg);
                    rest.extend(args);
                }
                break;
            }
            ("-V" | "--version", None) => return Ok(Action::Version),
            ("-m" | "--model", v) => query.model = value(MODEL, v, &mut args)?,
            ("-s" | "--system", v) => query.system = Some(value(SYSTEM, v, &mut args)?),
            ("-S" | "--system-text", v) => {
                query.system_text = Some(value(SYSTEM_TEXT, v, &mut args)?)
            }
            ("-c" | "--context", v) => {
                let size = value(CONTEXT, v, &mut args)?;
                if !matches!(size.as_str(), "low" | "medium" | "high") {
                    return Err(usage(&format!(
                        "error: option '{CONTEXT}' argument '{size}' is invalid. Allowed choices are low, medium, high."
                    )));
                }
                query.context = size;
            }
            ("--json", None) => query.format = Format::Json,
            ("--show-thinking", None) => query.thinking = true,
            ("--no-stream" | "--no-streaming", None) => {
                if query.format != Format::Json {
                    query.format = Format::Text;
                }
            }
            _ if !rest.is_empty() || (arg.starts_with('-') && arg != "-") => rest.push(arg),
            _ => operands.push(arg),
        }
    }
    if operands.first().is_some_and(|s| s == "config") {
        return config(operands.split_off(1), rest.into_iter());
    }
    if rest.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        return Ok(Action::Help);
    }
    if let Some(flag) = rest.first() {
        return Err(unknown(flag, false));
    }
    if operands.len() > 1 {
        return Err(excess(&operands, false));
    }
    query.prompt = operands.pop();
    Ok(Action::Ask(query))
}

fn config(
    mut operands: Vec<String>,
    mut args: impl Iterator<Item = String>,
) -> Result<Action, String> {
    let mut set = None;
    let (mut show, mut clear, mut path, mut help) = (false, false, false, false);
    let mut invalid = None;
    while let Some(arg) = args.next() {
        match split_flag(&arg) {
            ("--", None) => {
                operands.extend(args);
                break;
            }
            ("--set-api-key", v) => set = Some(value("--set-api-key <key>", v, &mut args)?),
            ("--show-api-key", None) => show = true,
            ("--clear-api-key", None) => clear = true,
            ("--path", None) => path = true,
            ("-h" | "--help", None) => help = true,
            _ if arg.starts_with('-') && arg != "-" && arg.parse::<f64>().is_err() => {
                invalid.get_or_insert(arg);
            }
            _ => operands.push(arg),
        }
    }
    if help {
        return Ok(Action::ConfigHelp);
    }
    if let Some(flag) = invalid {
        return Err(unknown(&flag, true));
    }
    if !operands.is_empty() {
        return Err(excess(&operands, true));
    }
    if let Some(key) = set.filter(|s| !s.is_empty()) {
        Ok(Action::Set(key))
    } else if show {
        Ok(Action::Show)
    } else if clear {
        Ok(Action::Clear)
    } else if path {
        Ok(Action::Path)
    } else {
        Err(CONFIG_HELP.into())
    }
}
