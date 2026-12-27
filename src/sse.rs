use crate::{
    answer::{Answer, StreamEnd},
    cli::Format,
    event::decode,
};
use std::io::{BufReader, Read};

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: Option<String>,
    after_cr: bool,
    started: bool,
}

impl Decoder {
    fn push(&mut self, byte: u8) -> Option<String> {
        let skip = self.after_cr && byte == b'\n';
        self.after_cr = byte == b'\r';
        if skip {
            return None;
        }
        if matches!(byte, b'\r' | b'\n') {
            return self.end_line();
        }
        self.line.push(byte);
        None
    }

    fn end_line(&mut self) -> Option<String> {
        let bytes = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&bytes);
        let line = if self.started {
            line.as_ref()
        } else {
            self.started = true;
            line.strip_prefix('\u{feff}').unwrap_or(&line)
        };
        if line.is_empty() {
            return self.data.take();
        }
        if let Some(data) = line.strip_prefix("data:") {
            if let Some(s) = &mut self.data {
                s.push('\n');
            }
            self.data
                .get_or_insert_default()
                .push_str(data.strip_prefix(' ').unwrap_or(data));
        }
        None
    }

    fn finish(mut self) -> Option<String> {
        self.end_line().or(self.data)
    }
}

fn events(
    body: impl Read,
    mut accept: impl FnMut(String) -> Result<(), String>,
) -> Result<StreamEnd, String> {
    let mut decoder = Decoder::default();
    for byte in BufReader::new(body).bytes() {
        let byte = match byte {
            Ok(byte) => byte,
            Err(error) => {
                return Ok(StreamEnd::Disconnected(format!(
                    "The connection to the Perplexity API failed: {error}"
                )));
            }
        };
        if let Some(data) = decoder.push(byte) {
            accept(data)?;
        }
    }
    if let Some(data) = decoder.finish() {
        accept(data)?;
    }
    Ok(StreamEnd::Eof)
}

pub fn render(
    body: impl Read,
    format: Format,
    thinking: bool,
    mut write: impl FnMut(&str) -> Result<(), String>,
) -> Result<Option<String>, String> {
    let mut text = String::new();
    let mut answer = Answer::new(thinking, |chunk| {
        if format == Format::Stream {
            write(chunk)
        } else {
            text.push_str(chunk);
            Ok(())
        }
    });
    let input = events(body, |data| {
        if data != "[DONE]" {
            let value = crate::js_json::parse(&data)?;
            answer.accept(decode(value)?)?;
        }
        Ok(())
    })?;
    let report = answer.finish(input)?;
    if format == Format::Json {
        text = report.json(&text);
    } else {
        text.push_str(&report.citations());
    }
    text.push('\n');
    write(&text)?;
    Ok(report.incomplete)
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
