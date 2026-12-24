use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{
    Serializer, Value,
    ser::PrettyFormatter,
    value::{RawValue, to_raw_value},
};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const KEY: &str = "perplexityApiKey";

fn directory() -> Result<PathBuf, String> {
    let root = if cfg!(target_os = "macos") {
        env::home_dir().map(|p| p.join("Library/Preferences"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|p| p.join(".config")))
    };
    Ok(root.ok_or("Cannot find home directory")?.join("askpplx"))
}

fn file_in(directory: &Path) -> PathBuf {
    directory.join("config.json")
}

pub fn path() -> Result<PathBuf, String> {
    Ok(file_in(&directory()?))
}

#[derive(Default)]
struct Config {
    fields: IndexMap<String, Box<RawValue>>,
    key: Option<String>,
}

fn read() -> Result<Config, String> {
    let file = path()?;
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let label = format!("The config file {}", file.display());
    let invalid = || format!("{label} is not valid JSON.");
    let input = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let fields: IndexMap<String, Box<RawValue>> =
        serde_json::from_str(input).map_err(|_| match serde_json::from_str::<Value>(input) {
            Ok(data) => format!(
                "{label} is invalid: {}",
                crate::js_json::invalid_type("object", Some(&data), None)
            ),
            Err(_) => invalid(),
        })?;
    let key = match fields.get(KEY) {
        None => None,
        Some(raw) => match serde_json::from_str(raw.get()).map_err(|_| invalid())? {
            Value::String(key) => Some(key),
            other => {
                return Err(format!(
                    "{label} is invalid: {}",
                    crate::js_json::invalid_type("string", Some(&other), Some(KEY))
                ));
            }
        },
    };
    Ok(Config { fields, key })
}

fn nonempty(key: Option<String>) -> Option<String> {
    key.filter(|value| !value.is_empty())
}

pub fn stored() -> Result<Option<String>, String> {
    Ok(nonempty(read()?.key))
}

pub fn effective() -> Result<Option<String>, String> {
    match env::var_os("PERPLEXITY_API_KEY") {
        Some(key) => Ok(nonempty(Some(key.to_string_lossy().into_owned()))),
        None => stored(),
    }
}

pub fn required() -> Result<String, String> {
    effective()?.ok_or_else(|| {
        let mut message="Perplexity API key is required\nSet it with: export PERPLEXITY_API_KEY='your-api-key'\nOr store it: askpplx config --set-api-key 'your-api-key'".to_string();
        if env::var_os("PERPLEXITY_API_KEY").is_some() {
            message.push_str("\nUnset PERPLEXITY_API_KEY to use a stored key.");
        }
        message
    })
}

pub fn save(key: Option<String>) -> Result<(), String> {
    let mut config = read()?.fields;
    if let Some(key) = key {
        let position = if config.contains_key(KEY) {
            0
        } else {
            config.len()
        };
        config.shift_insert(
            position,
            KEY.into(),
            to_raw_value(&key).map_err(|e| e.to_string())?,
        );
    } else {
        config.shift_remove(KEY);
    }
    let directory = directory()?;
    let file = file_in(&directory);
    let failure = |e: io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(&directory).map_err(failure)?;
    let mut temp = NamedTempFile::new_in(&directory).map_err(failure)?;
    config
        .serialize(&mut Serializer::with_formatter(
            &mut temp,
            PrettyFormatter::with_indent(b"\t"),
        ))
        .map_err(|e| e.to_string())?;
    temp.persist(&file).map_err(|e| failure(e.error))?;
    Ok(())
}

pub fn masked(key: Option<String>) -> Option<String> {
    let chars: Vec<_> = key?.encode_utf16().collect();
    match (chars.first_chunk::<4>(), chars.last_chunk::<4>()) {
        (Some(head), Some(tail)) if chars.len() > 16 => Some(format!(
            "{}...{}",
            String::from_utf16_lossy(head),
            String::from_utf16_lossy(tail)
        )),
        _ => Some("****".into()),
    }
}
