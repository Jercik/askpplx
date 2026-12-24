use serde::{Serialize, Serializer};
use serde_json::{Number, Value, value::RawValue};

pub fn invalid_type(expected: &str, value: Option<&Value>, path: Option<&str>) -> String {
    let received = match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::String(_)) => "string",
        Some(Value::Number(_)) => "number",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    };
    let mut msg = format!("✖ Invalid input: expected {expected}, received {received}");
    if let Some(path) = path {
        msg.push_str(&format!("\n  → at {path}"));
    }
    msg
}

pub fn number(n: &Number) -> String {
    ryu_js::Buffer::new()
        .format_finite(
            n.as_f64()
                .expect("a number without arbitrary precision converts to f64"),
        )
        .into()
}

pub struct Pretty<'a>(pub &'a Value);

impl Serialize for Pretty<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Number(n) => RawValue::from_string(number(n))
                .expect("a formatted finite number is valid JSON")
                .serialize(serializer),
            Value::Array(values) => serializer.collect_seq(values.iter().map(Pretty)),
            Value::Object(map) => {
                let mut fields: Vec<_> = map.iter().collect();
                fields.sort_by_key(|(key, _)| {
                    key.parse::<u32>()
                        .ok()
                        .filter(|index| index.to_string() == **key)
                        .unwrap_or(u32::MAX)
                });
                serializer.collect_map(fields.into_iter().map(|(key, value)| (key, Pretty(value))))
            }
            value => value.serialize(serializer),
        }
    }
}

pub fn parse(data: &str) -> Result<Value, String> {
    serde_json::from_str(data).map_err(|error| syntax(data, error))
}

fn syntax(data: &str, error: serde_json::Error) -> String {
    let line = error.line();
    let line_start: usize = data
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    let target = if error.is_eof() {
        data.len()
    } else {
        (line_start + error.column().saturating_sub(1)).min(data.len())
    };
    let (before, after) = (0..=target)
        .rev()
        .find_map(|offset| data.split_at_checked(offset))
        .expect("offset 0 is a character boundary");
    let line_prefix = before.rsplit_once('\n').map_or(before, |(_, line)| line);
    let position = before.encode_utf16().count();
    let column = line_prefix.encode_utf16().count() + 1;
    let location = format!("at position {position} (line {line} column {column})");
    let message = error.to_string();
    let after_comma = before.trim_end().ends_with(',');
    if message.starts_with("EOF while parsing a string") {
        return format!("Unterminated string in JSON {location}");
    }
    if message.starts_with("key must be a string")
        || message.starts_with("EOF while parsing an object")
        || message.starts_with("trailing comma") && after.starts_with('}')
    {
        if after_comma {
            return format!("Expected double-quoted property name in JSON {location}");
        }
        if before.trim_end().ends_with('{') {
            return format!("Expected property name or '}}' in JSON {location}");
        }
        return format!("Expected ',' or '}}' after property value in JSON {location}");
    }
    if message.starts_with("trailing characters") {
        return format!("Unexpected non-whitespace character after JSON {location}");
    }
    if message.starts_with("EOF while parsing a list")
        && !before.trim_end().ends_with('[')
        && !after_comma
    {
        return format!("Expected ',' or ']' after array element in JSON {location}");
    }
    if error.is_eof() {
        return "Unexpected end of JSON input".into();
    }
    if message.starts_with("expected ident")
        || message.starts_with("expected value")
        || message.starts_with("trailing comma")
    {
        if matches!(data, "undefined" | "NaN" | "Infinity" | "[object Object]") {
            return format!("\"{data}\" is not valid JSON");
        }
        let Some(token) = after.chars().next() else {
            return "Unexpected end of JSON input".into();
        };
        let chars: Vec<_> = data.encode_utf16().collect();
        let excerpt = if chars.len() <= 20 {
            format!("\"{data}\"")
        } else {
            let begin = position.saturating_sub(10);
            let end = (position + 10).min(chars.len());
            let left = if begin == 0 { "" } else { "..." };
            let right = if end == chars.len() { "" } else { "..." };
            format!(
                "{left}\"{}\"{right}",
                String::from_utf16_lossy(
                    chars
                        .get(begin..end)
                        .expect("the excerpt window lies within the input")
                )
            )
        };
        return format!("Unexpected token '{token}', {excerpt} is not valid JSON");
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn costs_and_numbered_keys_use_javascript_notation() {
        let value: Value =
            serde_json::from_str(r#"{"cost":0.000001,"12":1.0,"3":0.0000001,"other":[1.25,2.0]}"#)
                .unwrap();
        assert_eq!(
            serde_json::to_string(&Pretty(&value)).unwrap(),
            r#"{"3":1e-7,"12":1,"cost":0.000001,"other":[1.25,2]}"#
        );
    }
}

#[cfg(test)]
mod syntax_tests {
    use super::parse;

    #[test]
    fn malformed_input_keeps_the_json_parse_diagnostic() {
        assert_eq!(
            parse("\"x").unwrap_err(),
            "Unterminated string in JSON at position 2 (line 1 column 3)"
        );
        assert_eq!(
            parse("{").unwrap_err(),
            "Expected property name or '}' in JSON at position 1 (line 1 column 2)"
        );
        assert_eq!(
            parse("no").unwrap_err(),
            "Unexpected token 'o', \"no\" is not valid JSON"
        );
        assert_eq!(
            parse("{x").unwrap_err(),
            "Expected property name or '}' in JSON at position 1 (line 1 column 2)"
        );
        assert_eq!(
            parse("{\n\"é\":1,}").unwrap_err(),
            "Expected double-quoted property name in JSON at position 8 (line 2 column 7)"
        );
        assert_eq!(
            parse("[1").unwrap_err(),
            "Expected ',' or ']' after array element in JSON at position 2 (line 1 column 3)"
        );
        assert_eq!(
            parse("false!").unwrap_err(),
            "Unexpected non-whitespace character after JSON at position 5 (line 1 column 6)"
        );
        assert_eq!(
            parse("[1,]").unwrap_err(),
            "Unexpected token ']', \"[1,]\" is not valid JSON"
        );
        assert_eq!(
            parse("?").unwrap_err(),
            "Unexpected token '?', \"?\" is not valid JSON"
        );
    }
}
