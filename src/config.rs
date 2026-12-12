use serde::Serialize;
use serde_json::{Map, Serializer, Value, ser::PrettyFormatter};
use std::{env, fs, io, path::PathBuf};
use tempfile::NamedTempFile;

const KEY: &str = "perplexityApiKey";

pub fn path() -> Result<PathBuf, String> {
    let root = if cfg!(target_os = "macos") {
        env::home_dir().map(|p| p.join("Library/Preferences"))
    } else {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::home_dir().map(|p| p.join(".config")))
    };
    Ok(root
        .ok_or("Cannot find home directory")?
        .join("askpplx/config.json"))
}

fn read() -> Result<Map<String, Value>, String> {
    let file = path()?;
    let bytes = match fs::read(&file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let label = format!("The config file {}", file.display());
    let data: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|_| format!("{label} is not valid JSON."))?;
    let Value::Object(map) = data else {
        return Err(format!(
            "{label} is invalid: {}",
            crate::json::invalid_type("object", Some(&data), "")
        ));
    };
    if let Some(v) = map.get(KEY)
        && !v.is_string()
    {
        return Err(format!(
            "{label} is invalid: {}",
            crate::json::invalid_type("string", Some(v), KEY)
        ));
    }
    Ok(map)
}

pub fn stored() -> Result<Option<String>, String> {
    Ok(read()?.get(KEY).and_then(Value::as_str).map(str::to_owned))
}

pub fn effective() -> Result<Option<String>, String> {
    match env::var_os("PERPLEXITY_API_KEY") {
        Some(key) => Ok(Some(key.to_string_lossy().into_owned())),
        None => stored(),
    }
}

pub fn save(key: Option<String>) -> Result<(), String> {
    let mut config = read()?;
    if let Some(key) = key {
        let position = if config.contains_key(KEY) {
            0
        } else {
            config.len()
        };
        config.shift_insert(position, KEY.into(), Value::String(key));
    } else {
        config.shift_remove(KEY);
    }
    let file = path()?;
    let parent = file.parent().unwrap();
    let failure = |e: io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(parent).map_err(failure)?;
    let mut temp = NamedTempFile::new_in(parent).map_err(failure)?;
    crate::json::Pretty(&Value::Object(config))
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
    match chars.len() {
        0 => None,
        1..=16 => Some("****".into()),
        n => Some(format!(
            "{}...{}",
            String::from_utf16_lossy(&chars[..4]),
            String::from_utf16_lossy(&chars[n - 4..])
        )),
    }
}
