use crate::model::Model;
use serde_json::{Value, json};
use std::{
    io::Read,
    thread,
    time::{Duration, SystemTime},
};
use ureq::{
    Agent, Body,
    http::{self, StatusCode},
};
use url::Url;

pub const ENDPOINT: &str = "https://api.perplexity.ai/v1/agent";

pub fn request(model: &Model, context: &str, prompt: &str, system: &str) -> String {
    let (choice, model) = model.field();
    json!({
        (choice):model,
        "input":[{"type":"message","role":"system","content":system},{"type":"message","role":"user","content":prompt}],
        "tools":[{"type":"web_search","search_context_size":context}],
        "stream":true
    }).to_string()
}

fn backoff(attempt: u32) -> Option<Duration> {
    (attempt < 2).then(|| Duration::from_secs(1 << attempt))
}

fn before_send(redirects: u8, error: &ureq::Error) -> bool {
    if redirects != 0 {
        return false;
    }
    use ureq::{Error, Timeout};
    match error {
        Error::HostNotFound
        | Error::ConnectionFailed
        | Error::Timeout(Timeout::Resolve | Timeout::Connect) => true,
        Error::Io(error) => matches!(
            error.kind(),
            std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::HostUnreachable
        ),
        _ => false,
    }
}

fn retry(status: u16, header: Option<&str>, attempt: u32, now: SystemTime) -> Option<Duration> {
    let delay = backoff(attempt)?;
    if !matches!(status, 408 | 409 | 429 | 500..) {
        return None;
    }
    let Some(header) = header else {
        return Some(delay);
    };
    let seconds = header
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite())
        .or_else(|| {
            httpdate::parse_http_date(header)
                .ok()
                .map(|t| t.duration_since(now).unwrap_or_default().as_secs_f64())
        })
        .unwrap_or(delay.as_secs_f64());
    (seconds <= 60.0).then(|| Duration::from_millis((seconds * 1000.0) as u64))
}

fn message(body: Value) -> Option<String> {
    let fields = body.as_object()?;
    let error = match fields.get("error") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Object(obj)) => match obj.get("message") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return None,
        },
        _ => return None,
    };
    let detail = match fields.get("detail") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(entries)) => Some(
            entries
                .iter()
                .map(|e| e.get("msg")?.as_str())
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .filter(|msg| !msg.trim().is_empty())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => return None,
    };
    let message = match fields.get("message") {
        None => None,
        Some(Value::String(s)) => Some(s.clone()),
        _ => return None,
    };
    [error, detail, message]
        .into_iter()
        .flatten()
        .find(|text| !text.trim().is_empty())
}

fn failure(status: StatusCode, text: &str) -> String {
    let text = text.trim();
    if let Some(message) = serde_json::from_str(text).ok().and_then(message) {
        return message;
    }
    let status = match status.canonical_reason() {
        Some(reason) => format!("{} {reason}", status.as_u16()),
        None => status.as_u16().to_string(),
    };
    if text.is_empty() {
        status
    } else {
        format!("{status}: {text}")
    }
}

enum SendError {
    NotSent(String),
    Failed(String),
}

impl SendError {
    fn failed(error: impl std::fmt::Display) -> Self {
        Self::Failed(error.to_string())
    }
}

fn send(
    agent: &Agent,
    mut url: Url,
    key: &str,
    payload: &str,
) -> Result<http::Response<Body>, SendError> {
    let mut post = true;
    let mut authenticated = true;
    for redirects in 0..=20 {
        let mut request = http::Request::builder().uri(url.as_str());
        if authenticated {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        let response = if post {
            let req = request
                .method("POST")
                .header("Content-Type", "application/json")
                .body(payload)
                .map_err(SendError::failed)?;
            agent.run(req)
        } else {
            agent.run(request.body(()).map_err(SendError::failed)?)
        }
        .map_err(|error| {
            if before_send(redirects, &error) {
                SendError::NotSent(error.to_string())
            } else {
                SendError::failed(error)
            }
        })?;
        let status = response.status().as_u16();
        let Some(location) = response
            .headers()
            .get("location")
            .filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308))
        else {
            return Ok(response);
        };
        if redirects == 20 {
            return Err(SendError::failed("redirect count exceeded"));
        }
        let mut next = url
            .join(location.to_str().map_err(SendError::failed)?)
            .map_err(SendError::failed)?;
        if !matches!(next.scheme(), "http" | "https")
            || !next.username().is_empty()
            || next.password().is_some()
        {
            return Err(SendError::failed("invalid redirect URL"));
        }
        next.set_fragment(None);
        authenticated &= next.origin() == url.origin();
        post &= matches!(status, 307 | 308);
        url = next;
    }
    unreachable!()
}

pub fn post(url: &str, key: &str, payload: &str) -> Result<Body, String> {
    let url = Url::parse(url).map_err(|e| e.to_string())?;
    let agent = Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .max_redirects(0)
        .timeout_recv_response(Some(Duration::from_secs(300)))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(Duration::from_secs(300)))
        .build()
        .new_agent();
    let mut attempt = 0;
    loop {
        let delay = match send(&agent, url.clone(), key, payload) {
            Err(SendError::NotSent(error)) => backoff(attempt)
                .ok_or_else(|| format!("Cannot connect to the Perplexity API: {error}"))?,
            Err(SendError::Failed(error)) => {
                return Err(format!("The Perplexity API request failed: {error}"));
            }
            Ok(response) => {
                let status = response.status();
                if matches!(status.as_u16(), 204 | 205) {
                    return Err("The Perplexity API returned no response body".into());
                }
                if status.is_success() {
                    return Ok(response.into_body());
                }
                let header = response
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok());
                let Some(delay) = retry(status.as_u16(), header, attempt, SystemTime::now()) else {
                    let mut bytes = Vec::new();
                    response
                        .into_body()
                        .into_reader()
                        .read_to_end(&mut bytes)
                        .map_err(|e| e.to_string())?;
                    return Err(failure(status, &String::from_utf8_lossy(&bytes)));
                };
                delay
            }
        };
        thread::sleep(delay);
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::{self, Action, Format, Query},
        sse,
    };
    use tiny_http::{Header, Response, Server};

    fn query(args: &[&str]) -> Query {
        let Action::Ask(query) = cli::parse(args.iter().map(std::ffi::OsString::from)).unwrap()
        else {
            panic!("expected a query")
        };
        query
    }

    #[test]
    fn model_ids_and_prompt_overrides() {
        let q = query(&[
            "-mperplexity/sonar",
            "-s",
            "missing",
            "-S",
            "  verbatim ",
            "--no-streaming",
        ]);
        let payload = request(
            &q.model,
            &q.context,
            "  hello",
            &crate::system_prompt(&q).unwrap(),
        );
        assert_eq!(
            serde_json::from_str::<Value>(&payload).unwrap(),
            json!({
                "model":"perplexity/sonar",
                "input":[{"type":"message","role":"system","content":"  verbatim "},{"type":"message","role":"user","content":"  hello"}],
                "tools":[{"type":"web_search","search_context_size":"high"}],
                "stream":true
            })
        );
        assert!(q.format == Format::Text);
    }

    fn receive(server: &Server) -> tiny_http::Request {
        server
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .expect("expected an HTTP request")
    }

    fn retry_response(server: &Server, status: u16, reason: &str) {
        receive(server)
            .respond(
                Response::from_string(reason)
                    .with_status_code(status)
                    .with_header(Header::from_bytes("Retry-After", "0").unwrap()),
            )
            .unwrap();
    }

    #[test]
    fn retries_then_streams_the_answer_from_the_agent_endpoint() {
        use std::{io::Write, sync::mpsc};
        let (send, received) = mpsc::channel();
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/agent", server.server_addr());
        let client = thread::spawn(move || {
            let payload = request(&query(&[]).model, "low", "What is new?", "Be brief.");
            let response = post(&url, "example", &payload).unwrap();
            let mut answer = String::new();
            sse::render(response.into_reader(), Format::Stream, false, |s| {
                answer.push_str(s);
                if answer == "Hi" {
                    send.send(()).unwrap();
                }
                Ok(())
            })
            .unwrap();
            answer
        });
        retry_response(&server, 429, "Slow down");
        let mut req = receive(&server);
        assert_eq!(ENDPOINT, "https://api.perplexity.ai/v1/agent");
        assert_eq!(req.url(), "/v1/agent");
        assert_eq!(req.method().as_str(), "POST");
        assert!(
            req.headers()
                .iter()
                .any(|h| h.field.equiv("Content-Type") && h.value == "application/json")
        );
        assert!(
            req.headers()
                .iter()
                .any(|h| h.field.equiv("Authorization") && h.value == "Bearer example")
        );
        let data: Value = serde_json::from_reader(req.as_reader()).unwrap();
        assert_eq!(
            data,
            json!({
                "preset":"medium",
                "input":[{"type":"message","role":"system","content":"Be brief."},{"type":"message","role":"user","content":"What is new?"}],
                "tools":[{"type":"web_search","search_context_size":"low"}],
                "stream":true
            })
        );
        let delta = b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hi\"}\n\n";
        let done = b"data: {\"type\":\"response.completed\"}\n\n";
        let mut writer = req.into_writer();
        write!(
            writer,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n",
            delta.len() + done.len()
        )
        .unwrap();
        writer.write_all(delta).unwrap();
        writer.flush().unwrap();
        received
            .recv_timeout(Duration::from_secs(5))
            .expect("the answer should arrive before completion");
        writer.write_all(done).unwrap();
        writer.flush().unwrap();
        assert_eq!(client.join().unwrap(), "Hi\n");
    }

    fn redirect(req: tiny_http::Request, status: u16, location: &str) {
        req.respond(
            Response::empty(status).with_header(Header::from_bytes("Location", location).unwrap()),
        )
        .unwrap();
    }

    fn authorization(req: &tiny_http::Request) -> Option<&str> {
        req.headers()
            .iter()
            .find(|h| h.field.equiv("Authorization"))
            .map(|h| h.value.as_str())
    }

    #[test]
    fn same_origin_redirects_keep_the_key_and_308_repeats_the_post() {
        let request = |status| {
            let server = Server::http("127.0.0.1:0").unwrap();
            let url = format!("http://{}/v1/agent", server.server_addr());
            let client = thread::spawn(move || post(&url, "example", "{}").unwrap());
            redirect(receive(&server), status, "next");
            let mut next = receive(&server);
            assert_eq!(next.url(), "/v1/next");
            assert_eq!(authorization(&next), Some("Bearer example"));
            let mut payload = String::new();
            next.as_reader().read_to_string(&mut payload).unwrap();
            let method = next.method().as_str().to_owned();
            let content_type = next.headers().iter().any(|h| h.field.equiv("Content-Type"));
            next.respond(Response::from_string("ok")).unwrap();
            client.join().unwrap();
            (method, payload, content_type)
        };
        assert_eq!(request(301), ("GET".into(), "".into(), false));
        assert_eq!(request(302), ("GET".into(), "".into(), false));
        assert_eq!(request(303), ("GET".into(), "".into(), false));
        assert_eq!(request(308), ("POST".into(), "{}".into(), true));
    }

    #[test]
    fn a_307_repeats_the_post_before_a_302_switches_to_get() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/agent", server.server_addr());
        let client = thread::spawn(move || post(&url, "example", "{}").unwrap());
        redirect(receive(&server), 307, "next");
        let mut repeated = receive(&server);
        assert_eq!(repeated.method().as_str(), "POST");
        assert!(
            repeated
                .headers()
                .iter()
                .any(|h| h.field.equiv("Content-Type") && h.value == "application/json")
        );
        assert_eq!(repeated.url(), "/v1/next");
        assert_eq!(authorization(&repeated), Some("Bearer example"));
        let mut payload = String::new();
        repeated.as_reader().read_to_string(&mut payload).unwrap();
        assert_eq!(payload, "{}");
        redirect(repeated, 302, "/final");
        let final_request = receive(&server);
        assert_eq!(final_request.method().as_str(), "GET");
        assert_eq!(authorization(&final_request), Some("Bearer example"));
        assert!(
            !final_request
                .headers()
                .iter()
                .any(|h| h.field.equiv("Content-Type"))
        );
        final_request.respond(Response::from_string("ok")).unwrap();
        client.join().unwrap();
    }

    #[test]
    fn redirects_never_restore_authorization_after_crossing_origins() {
        let origin = Server::http("127.0.0.1:0").unwrap();
        let other = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/agent", origin.server_addr());
        let client = thread::spawn(move || post(&url, "example", "{}").unwrap());
        redirect(
            receive(&origin),
            308,
            &format!("http://{}/other", other.server_addr()),
        );
        let outbound = receive(&other);
        assert_eq!(outbound.method().as_str(), "POST");
        assert_eq!(authorization(&outbound), None);
        redirect(
            outbound,
            307,
            &format!("http://{}/final", origin.server_addr()),
        );
        let returning = receive(&origin);
        assert_eq!(authorization(&returning), None);
        returning.respond(Response::from_string("ok")).unwrap();
        client.join().unwrap();
    }

    #[test]
    fn third_failure_is_reported() {
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", server.server_addr());
        let client = thread::spawn(move || post(&url, "example", "{}").unwrap_err());
        retry_response(&server, 408, "first");
        retry_response(&server, 409, "second");
        retry_response(&server, 503, r#"{"error":{"message":"third"}}"#);
        assert_eq!(client.join().unwrap(), "third");
    }

    fn read_post(listener: &std::net::TcpListener) -> std::net::TcpStream {
        use std::io::{BufRead, BufReader};
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        fn read_headers(reader: &mut impl BufRead) -> std::io::Result<String> {
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                if reader.read_line(&mut headers)? == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
            }
            Ok(headers)
        }
        let headers = read_headers(&mut reader).unwrap();
        assert!(headers.starts_with("POST /v1/agent HTTP/1.1\r\n"));
        let mut payload = [0; 2];
        reader.read_exact(&mut payload).unwrap();
        assert_eq!(&payload, b"{}");
        reader.into_inner()
    }

    #[test]
    fn lost_response_headers_do_not_replay_the_post() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/agent", listener.local_addr().unwrap());
        let client = thread::spawn(move || post(&url, "example", "{}"));
        let first = read_post(&listener);
        let server = Server::from_listener(listener, None).unwrap();
        thread::scope(|scope| {
            let replay = scope.spawn(|| {
                let request = server.recv().ok()?;
                request.respond(Response::from_string("replayed")).unwrap();
                Some(())
            });
            drop(first);
            let result = client.join();
            server.unblock();
            assert!(replay.join().unwrap().is_none());
            assert!(
                result
                    .unwrap()
                    .unwrap_err()
                    .starts_with("The Perplexity API request failed: ")
            );
        });
    }

    #[test]
    fn only_connection_setup_errors_are_safe_to_retry() {
        assert!(before_send(0, &ureq::Error::HostNotFound));
        assert!(!before_send(1, &ureq::Error::HostNotFound));
        assert!(before_send(
            0,
            &ureq::Error::Timeout(ureq::Timeout::Connect)
        ));
        assert!(!before_send(
            0,
            &ureq::Error::Timeout(ureq::Timeout::RecvResponse)
        ));
        assert!(!before_send(
            0,
            &ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into())
        ));
    }

    #[test]
    fn backoff_respects_retry_after_and_stops_after_two_retries() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(2);
        assert_eq!(retry(429, Some("3"), 0, now), Some(Duration::from_secs(3)));
        assert_eq!(
            retry(429, Some("Thu, 01 Jan 1970 00:00:07 GMT"), 1, now),
            Some(Duration::from_secs(5))
        );
        assert_eq!(retry(503, None, 0, now), Some(Duration::from_secs(1)));
        assert_eq!(
            retry(502, Some("invalid"), 1, now),
            Some(Duration::from_secs(2))
        );
        assert_eq!(retry(503, None, 2, now), None);
        assert_eq!(retry(429, Some("180"), 0, now), None);
        assert_eq!(retry(401, None, 0, now), None);
    }

    #[test]
    fn errors_include_the_api_message_or_the_status_and_raw_body() {
        assert_eq!(
            failure(
                StatusCode::BAD_REQUEST,
                r#"{"error":"","detail":"Invalid model"}"#
            ),
            "Invalid model"
        );
        assert_eq!(
            failure(StatusCode::BAD_REQUEST, r#"{"error":" ","detail":[]}"#),
            r#"400 Bad Request: {"error":" ","detail":[]}"#
        );
        assert_eq!(
            failure(
                StatusCode::BAD_REQUEST,
                r#"{"detail":[{"msg":"one"},{"msg":" "},{"msg":"two"}]}"#
            ),
            "one, two"
        );
        assert_eq!(
            failure(
                StatusCode::BAD_REQUEST,
                r#"{"detail":{"message":"bad model"}}"#
            ),
            r#"400 Bad Request: {"detail":{"message":"bad model"}}"#
        );
        assert_eq!(
            failure(StatusCode::BAD_REQUEST, " upstream down\n"),
            "400 Bad Request: upstream down"
        );
        assert_eq!(failure(StatusCode::BAD_REQUEST, ""), "400 Bad Request");
    }
}
