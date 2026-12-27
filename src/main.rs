mod answer;
mod api;
mod cli;
mod config;
mod event;
mod js_json;
mod model;
mod report;
mod sse;
mod text;

use cli::{Action, Query};
use std::{
    env, fs,
    io::{self, IsTerminal, Read, Write},
    process::{self, ExitCode},
};

fn diagnose(message: impl std::fmt::Display) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "a failed stderr write leaves nowhere to report it, and must not change the exit status of a finished command"
    )]
    let _ = writeln!(io::stderr().lock(), "{message}");
}

fn stdout(text: impl AsRef<[u8]>) -> Result<(), String> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_ref()).and_then(|_| out.flush()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => process::exit(0),
        Err(e) => Err(e.to_string()),
    }
}

fn prompt(raw: &str) -> &str {
    raw.trim_end_matches(whitespace)
}

fn whitespace(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

fn stdin_text(reader: impl Read, limit: usize) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    if text.len() > limit {
        let size = if limit.is_multiple_of(1024 * 1024) {
            format!("{} MiB", limit / (1024 * 1024))
        } else {
            format!("{limit}-byte")
        };
        if bytes.len() <= limit {
            return Err(format!(
                "Input too large: exceeds {size} limit after replacing invalid UTF-8"
            ));
        }
        return Err(format!("Input too large: exceeds {size} limit"));
    }
    Ok(text.into_owned())
}

fn system_prompt(query: &Query) -> Result<String, String> {
    if let Some(text) = &query.system_text {
        return Ok(text.clone());
    }
    let Some(path) = &query.system else {
        return Ok(include_str!("prompts/default-system.md")
            .trim_matches(whitespace)
            .into());
    };
    let name = path.display();
    let bytes = fs::read(path).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => format!("System prompt file not found: {name}"),
        io::ErrorKind::PermissionDenied => {
            format!("Permission denied reading system prompt: {name}")
        }
        _ => format!("Failed to read system prompt file: {name}: {e}"),
    })?;
    Ok(String::from_utf8_lossy(&bytes)
        .trim_matches(whitespace)
        .into())
}

fn run(action: Action) -> Result<ExitCode, String> {
    match action {
        Action::Version => stdout(concat!(env!("CARGO_PKG_VERSION"), "\n"))?,
        Action::Help => {
            let key = match config::effective() {
                Ok(key) => Ok(config::masked(key)),
                Err(error) => {
                    diagnose(format_args!("Error: {error}"));
                    Err(())
                }
            };
            stdout(format!("{}\n", cli::help(key)))?;
        }
        Action::ConfigHelp => stdout(format!("{}\n", cli::config_help()))?,
        Action::Set(key) => {
            config::save(Some(key))?;
            diagnose("API key stored successfully.");
        }
        Action::Clear => {
            config::save(None)?;
            diagnose("API key cleared.");
        }
        Action::Path => {
            use std::os::unix::ffi::OsStringExt;
            let mut path = config::path()?.into_os_string().into_vec();
            path.push(b'\n');
            stdout(path)?;
        }
        Action::Show => match config::masked(config::stored()?) {
            Some(key) => stdout(format!("API key: {key}\n"))?,
            None => stdout("No API key stored.\n")?,
        },
        Action::Ask(mut query) => {
            let raw = match query.prompt.take() {
                Some(prompt) => prompt,
                None if io::stdin().is_terminal() => String::new(),
                None => stdin_text(io::stdin().lock(), 10 * 1024 * 1024)?,
            };
            let prompt = prompt(&raw);
            if prompt.is_empty() {
                diagnose(cli::usage(
                    "Missing prompt. Try either command:\n  askpplx \"What is new?\"\n  cat article.txt | askpplx -S \"Summarize this article\"\nUse -S to give an instruction when reading from stdin.",
                    false,
                ));
                return Ok(ExitCode::FAILURE);
            }
            let key = config::required()?;
            let payload = api::request(
                &query.model,
                &query.context,
                prompt,
                &system_prompt(&query)?,
            );
            let body = api::post(api::ENDPOINT, &key, &payload)?;
            if let Some(reason) =
                sse::render(body.into_reader(), query.format, query.thinking, |text| {
                    stdout(text)
                })?
            {
                diagnose(format_args!(
                    "Warning: the response is incomplete ({reason})."
                ));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match cli::parse(env::args_os().skip(1)) {
        Err(message) => diagnose(message),
        Ok(action) => match run(action) {
            Ok(code) => return code,
            Err(error) => diagnose(format_args!("Error: {error}")),
        },
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdin_limit_counts_utf8_bytes() {
        assert_eq!(
            stdin_text("Hi".as_bytes().chain("!".as_bytes()), 3).unwrap(),
            "Hi!"
        );
        assert_eq!(stdin_text("ż".as_bytes(), 2).unwrap(), "ż");
        assert_eq!(stdin_text(&[0xff][..], 3).unwrap(), "�");
        assert_eq!(
            stdin_text(&[0xff][..], 2).unwrap_err(),
            "Input too large: exceeds 2-byte limit after replacing invalid UTF-8"
        );
        assert_eq!(
            stdin_text("ż!".as_bytes(), 2).unwrap_err(),
            "Input too large: exceeds 2-byte limit"
        );
    }

    #[test]
    fn prompt_keeps_leading_indentation_but_drops_trailing_whitespace() {
        assert_eq!(prompt("  hello \n\t"), "  hello");
        assert_eq!(prompt(" \t\n"), "");
    }
}
