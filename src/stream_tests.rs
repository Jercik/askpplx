use super::*;
use std::io;

fn capture(body: &str, format: Format, thinking: bool) -> (String, Result<Option<String>, String>) {
    let mut out = String::new();
    let result = render(body.as_bytes(), format, thinking, |s| {
        out.push_str(s);
        Ok(())
    });
    (out, result)
}

#[test]
fn separates_events_across_cr_lf_and_utf8_boundaries() {
    let body = "\u{feff}: comment\r\revent: message\rdata: first\r"
        .as_bytes()
        .chain("\ndata: second\r\n\r\ndata: za".as_bytes())
        .chain(&[0xc5][..])
        .chain(&[0xbc][..])
        .chain("\r\rdata: last".as_bytes());
    let mut data = Vec::new();
    events(body, |s| {
        data.push(s);
        Ok(())
    })
    .unwrap();
    assert_eq!(data, ["first\nsecond", "zaż", "last"]);
}

struct Checkpoint<F>(F);
impl<F: Fn()> Read for Checkpoint<F> {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        (self.0)();
        Ok(0)
    }
}

struct Recording {
    checkpoints: Vec<String>,
    output: String,
    result: Result<Option<String>, String>,
}

fn render_in_steps(steps: &[&str], tail: impl Read) -> Recording {
    let output = std::cell::RefCell::new(String::new());
    let checkpoints = std::cell::RefCell::new(Vec::new());
    let mut input: Box<dyn Read + '_> = Box::new(tail);
    for body in steps.iter().rev() {
        let checkpoint = Checkpoint(|| checkpoints.borrow_mut().push(output.borrow().clone()));
        input = Box::new(body.as_bytes().chain(checkpoint).chain(input));
    }
    let result = render(input, Format::Stream, false, |s| {
        output.borrow_mut().push_str(s);
        Ok(())
    });
    Recording {
        checkpoints: checkpoints.into_inner(),
        output: output.into_inner(),
        result,
    }
}

#[track_caller]
fn assert_disconnect(steps: &[&str], checkpoints: &[&str], expected: &str) {
    struct Disconnect;
    impl Read for Disconnect {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("other side closed"))
        }
    }

    let Recording {
        output,
        result,
        checkpoints: actual,
    } = render_in_steps(steps, Disconnect);
    assert_eq!(actual, checkpoints);
    assert_eq!(output, expected);
    assert_eq!(
        result.unwrap_err(),
        "The connection to the Perplexity API failed: other side closed"
    );
}

#[test]
fn streams_before_the_next_read_and_resumes_when_an_item_supplies_its_index() {
    let first =
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"Hel\"}\r\r";
    let snapshot =
        "data: {\"type\":\"response.output_text.done\",\"item_id\":\"m\",\"text\":\"Hello\"}\r\r";
    let item = "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"m\",\"content\":[]}}\r\r";
    assert_disconnect(&[first, snapshot, item], &["Hel", "Hel", "Hello"], "Hello");
}

#[test]
fn failures_keep_only_already_streamed_text() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"partial"}

data: {"type":"response.output_text.done","item_id":"m","text":"partial answer"}

data: {"type":"response.failed","error":{"message":"quota exceeded"}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("partial".into(), Err("quota exceeded".into()))
    );
    assert_eq!(
        capture(body, Format::Text, false),
        ("".into(), Err("quota exceeded".into()))
    );
    assert_eq!(
        capture(body, Format::Json, false),
        ("".into(), Err("quota exceeded".into()))
    );
    assert_eq!(
        capture("data: [DONE]", Format::Text, false).1.unwrap_err(),
        "The Perplexity API ended the response before it completed"
    );
}

#[test]
fn malformed_events_name_the_invalid_field() {
    assert_eq!(
        capture(r#"data: {"type":7}"#, Format::Stream, false)
            .1
            .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected string, received number\n  → at type"
    );
    let invalid_search = r#"data: {"type":"response.output_item.done","item":{"type":"search_results","results":[{"title":"No URL"}]}}"#;
    assert_eq!(
        capture(invalid_search, Format::Stream, false)
            .1
            .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected string, received undefined\n  → at results[0].url"
    );
}

#[test]
fn keeps_later_text_in_arrival_order_behind_unresolved_completions() {
    let first = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"A"}

data: {"type":"response.output_text.delta","output_index":1,"delta":"B"}

data: {"type":"response.output_text.done","item_id":"m1","text":"Aa"}

data: {"type":"response.output_text.done","item_id":"m2","text":"Bb"}

data: {"type":"response.output_item.done","output_index":0,"item":{"type":"message","id":"m1"}}

data: {"type":"response.output_text.delta","item_id":"m3","delta":"C"}

"#;
    let rest = r#"data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m1"},{"type":"message","id":"m2"}]}}"#;
    let recording = render_in_steps(&[first], rest.as_bytes());
    assert_eq!(recording.checkpoints, ["ABa"]);
    assert_eq!(recording.output, "ABabC\n");
    assert_eq!(recording.result, Ok(None));
}

#[test]
fn completion_with_null_text_stops_even_the_first_late_delta() {
    let body = r#"data: {"type":"response.output_text.done","item_id":"m1","text":null}

data: {"type":"response.output_text.delta","item_id":"m1","delta":"!"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m1","content":[{"type":"output_text","text":"Hello"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello\n".into(), Ok(None))
    );
}

#[test]
fn same_text_in_distinct_messages_is_not_a_duplicate() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"ha"}

data: {"type":"response.output_item.done","item":{"type":"message","id":"second","content":[{"type":"output_text","text":"ha"}]}}

data: {"type":"response.output_text.delta","item_id":"m3","delta":"!"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"first","content":[{"type":"output_text","text":"ha"}]},{"type":"message","id":"second","content":[{"type":"output_text","text":"ha"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("haha!\n".into(), Ok(None))
    );
}

#[test]
fn merges_deltas_under_both_names_in_the_order_they_were_emitted() {
    let body = r#"data: {"type":"response.output_text.delta","item_id":"m","delta":"Hel"}

data: {"type":"response.output_text.delta","output_index":0,"delta":"lo"}

data: {"type":"response.output_text.done","item_id":"m"}

data: {"type":"response.output_text.delta","item_id":"m","delta":"!"}

data: {"type":"response.incomplete","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"Hello world"}]}],"incomplete_details":{"reason":"max_output_tokens"}}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello world\n".into(), Ok(Some("max_output_tokens".into())))
    );
}

#[test]
fn correlates_multiple_contents_and_recovers_only_the_missing_suffix() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"Hel"}

data: {"type":"response.output_text.delta","item_id":"m","delta":"lo"}

data: {"type":"response.output_text.done","item_id":"m","text":"Hello "}

data: {"type":"response.output_text.delta","item_id":"m","content_index":1,"delta":"wo"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"Hello "},{"type":"output_text","text":"world"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello world\n".into(), Ok(None))
    );
}

#[test]
fn thinking_and_numbered_sources_keep_their_order() {
    let body = r#"data: {"type":"response.reasoning.search_queries","thought":"ignored"}

data: {"type":"response.reasoning.started","thought":"plan "}

data: {"type":"response.reasoning.search_queries","thought":"search","queries":["q","q"]}

data: {"type":"response.reasoning.stopped"}

data: {"type":"response.output_item.done","item":{"type":"message","content":[{"type":"output_text","text":"  result  ","annotations":[{"url":"https://a.example"},{"url":"https://b.example"}]}]}}

data: {"type":"response.reasoning.search_results","results":[{"id":12,"title":"A","url":"https://a.example"},{"id":3,"title":"A again","url":"https://a.example"}]}

data: {"type":"response.completed","response":{"output":[{"type":"finance_results","results":[{"symbol":"A"}]},{"type":"fetch_url_results","contents":[{"title":"B","url":"https://b.example"},{"title":"C","url":"https://c.example"}]}]}}

data: [DONE]"#;
    assert_eq!(
        capture(body, Format::Stream, true).0,
        "<think>plan search</think>  result  \n\nSources:\n[12] https://a.example\n[3] https://a.example\n- https://b.example\n- https://c.example\n"
    );
    assert_eq!(
        capture(body, Format::Text, false).0,
        "  result  \n\nSources:\n[12] https://a.example\n[3] https://a.example\n- https://b.example\n- https://c.example\n"
    );
    let plain: serde_json::Value =
        serde_json::from_str(&capture(body, Format::Json, false).0).unwrap();
    assert_eq!(plain["text"], "  result  ");
    assert_eq!(
        plain["providerMetadata"]["perplexity"]["searchQueries"],
        serde_json::json!(["q"])
    );
    assert!(plain.get("incompleteReason").is_none());
}

#[test]
fn json_includes_usage_costs_metadata_and_incomplete_reason() {
    let body = r#"data: {"type":"response.reasoning.started","thought":"check"}

data: {"type":"response.reasoning.stopped"}

data: {"type":"response.output_text.delta","delta":"answer"}

data: {"type":"response.incomplete","response":{"output":[{"type":"search_results","queries":["news"],"results":[{"id":3,"title":"A","url":"https://a.example","snippet":"snippet"}]}],"usage":{"input_tokens":100,"output_tokens":40,"input_tokens_details":{"cached_tokens":30},"output_tokens_details":{"reasoning_tokens":10},"tool_calls_details":{"web_search":{"invocation":2}},"cost":{"currency":"USD","total_cost":0.01}}}}"#;
    let (text, result) = capture(body, Format::Json, true);
    assert_eq!(result, Ok(Some("unknown reason".into())));
    assert!(text.starts_with("{\n  \"text\": \"<think>check</think>answer\",\n  \"sources\": ["));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({
            "text":"<think>check</think>answer",
            "sources":[{"type":"source","sourceType":"url","id":"3","url":"https://a.example","title":"A","providerMetadata":{"perplexity":{"resultId":3,"snippet":"snippet","date":null,"lastUpdated":null,"source":null}}}],
            "usage":{"inputTokens":100,"inputTokenDetails":{"noCacheTokens":70,"cacheReadTokens":30,"cacheWriteTokens":0},"outputTokens":40,"outputTokenDetails":{"textTokens":30,"reasoningTokens":10},"totalTokens":140},
            "providerMetadata":{"perplexity":{"usage":{"citationTokens":null,"numSearchQueries":2},"images":null,"searchQueries":["news"],
            "cost":{"inputTokensCost":null,"outputTokensCost":null,"requestCost":null,"totalCost":0.01,"currency":"USD","cacheCreationCost":null,"cacheReadCost":null,"toolCallsCost":null},
            "toolCalls":{"web_search":{"invocation":2}}}},
            "incompleteReason":"unknown reason"
        })
    );
}

#[test]
fn invalid_json_and_non_objects_are_not_accepted_as_events() {
    assert_eq!(
        capture("data: not json", Format::Stream, false)
            .1
            .unwrap_err(),
        "Unexpected token 'o', \"not json\" is not valid JSON"
    );
    assert_eq!(
        capture("data: {", Format::Text, false).1.unwrap_err(),
        "Expected property name or '}' in JSON at position 1 (line 1 column 2)"
    );
    assert_eq!(
        capture("data: []", Format::Json, false).1.unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received array"
    );
}

#[test]
fn an_index_only_snapshot_does_not_repeat_an_id_only_prefix() {
    let body = r#"data: {"type":"response.output_text.delta","item_id":"m","delta":"Hel"}

data: {"type":"response.output_text.done","output_index":0,"text":"Hello"}

data: {"type":"response.output_text.delta","item_id":"n","delta":"!"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"Hello"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello!\n".into(), Ok(None))
    );
}

#[test]
fn an_empty_delta_has_no_unresolved_prefix() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":""}

data: {"type":"response.output_text.done","item_id":"m","text":"Hello"}

data: {"type":"response.output_text.delta","item_id":"n","delta":"!"}

"#;
    assert_disconnect(&[body], &["Hello!"], "Hello!");
}

#[test]
fn disconnected_stream_delivers_queued_text_before_the_error() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"A"}

data: {"type":"response.output_text.done","item_id":"m","text":"B"}

data: {"type":"response.output_text.delta","item_id":"n","delta":"C"}

"#;
    assert_disconnect(&[body], &["A"], "ABC");
}

#[test]
fn an_empty_delta_can_still_identify_a_deferred_completion() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"Hel"}

data: {"type":"response.output_text.done","item_id":"m","text":"Hello"}

"#;
    let link = r#"data: {"type":"response.output_text.delta","item_id":"m","output_index":0,"delta":""}

"#;
    assert_disconnect(&[body, link], &["Hel", "Hello"], "Hello");
}

#[test]
fn late_indexed_delta_after_an_id_only_empty_completion() {
    let body = r#"data: {"type":"response.output_text.done","item_id":"m","text":null}

data: {"type":"response.output_text.delta","output_index":0,"delta":"!"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"Hello"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello\n".into(), Ok(None))
    );
}

#[test]
fn late_id_only_delta_after_an_indexed_empty_completion() {
    let body = r#"data: {"type":"response.output_text.done","output_index":0,"text":null}

data: {"type":"response.output_text.delta","item_id":"m","delta":"!"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"Hello"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hello\n".into(), Ok(None))
    );
}

#[test]
fn numeric_item_ids_do_not_collide_with_other_message_indices() {
    let body = r#"data: {"type":"response.output_text.done","item_id":"0","text":null}

data: {"type":"response.output_text.delta","output_index":0,"delta":"First"}

data: {"type":"response.output_text.delta","item_id":"0","content_index":1,"delta":"Second"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m"},{"type":"message","id":"0"}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("FirstSecond\n".into(), Ok(None))
    );
}

#[test]
fn nested_records_require_objects_not_positional_arrays() {
    assert_eq!(
        capture(
            r#"data: {"type":"response.completed","response":[[],null,null]}"#,
            Format::Stream,
            false
        )
        .1
        .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received array\n  → at response"
    );
    assert_eq!(
        capture(r#"data: {"type":"response.completed","response":{"output":[],"usage":[1,2,null,null,null,null]}}"#,Format::Stream,false).1.unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received array\n  → at response.usage"
    );
    assert_eq!(
        capture(
            r#"data: {"type":"response.failed","error":["bad"]}"#,
            Format::Stream,
            false
        )
        .1
        .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received array\n  → at error"
    );
}

#[test]
fn equivalent_indices_refer_to_the_same_text() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":1.0,"content_index":-0.0,"delta":"Hi"}

data: {"type":"response.output_text.done","output_index":1,"text":"Hi!"}

data: {"type":"response.completed"}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("Hi!\n".into(), Ok(None))
    );
}

#[test]
fn scalar_events_report_the_received_type() {
    assert_eq!(
        capture("data: 5", Format::Text, false).1.unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received number"
    );
    assert_eq!(
        capture(r#"data: "x""#, Format::Json, false).1.unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected object, received string"
    );
}

#[test]
fn answer_text_is_not_reasoning_when_the_stop_event_is_missing() {
    let delta = r#"data: {"type":"response.reasoning.started","thought":"checking"}

data: {"type":"response.output_text.delta","delta":"Hi"}

data: {"type":"response.completed"}"#;
    assert_eq!(
        capture(delta, Format::Stream, true),
        ("<think>checking</think>Hi\n".into(), Ok(None))
    );
    let snapshot = r#"data: {"type":"response.reasoning.started","thought":"checking"}

data: {"type":"response.incomplete","response":{"output":[{"type":"message","content":[{"type":"output_text","text":"Hi"}]}]}}"#;
    assert_eq!(
        capture(snapshot, Format::Text, true),
        (
            "<think>checking</think>Hi\n".into(),
            Ok(Some("unknown reason".into()))
        )
    );
}

#[test]
fn empty_failure_messages_use_the_default_diagnostic() {
    assert_eq!(
        capture(
            r#"data: {"type":"response.failed","error":{"message":""}}"#,
            Format::Stream,
            false
        ),
        ("".into(), Err("Perplexity response failed".into()))
    );
}

#[test]
fn type_errors_distinguish_numeric_fields_and_array_elements() {
    assert_eq!(
        capture(
            r#"data: {"type":"response.completed","output_index":"0"}"#,
            Format::Text,
            false
        )
        .1
        .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected number, received string\n  → at output_index"
    );
    assert_eq!(
        capture(
            r#"data: {"type":"response.completed","queries":[5]}"#,
            Format::Text,
            false
        )
        .1
        .unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected string, received number\n  → at queries[0]"
    );
    assert_eq!(capture(r#"data: {"type":"response.completed","response":{"output":[],"usage":{"output_tokens":5}}}"#, Format::Text,false).1.unwrap_err(),"Unexpected event from the Perplexity API: ✖ Invalid input: expected number, received undefined\n  → at response.usage.input_tokens");
}

#[test]
fn empty_reasoning_blocks_do_not_emit_tags() {
    let body = r#"data: {"type":"response.reasoning.started"}

data: {"type":"response.reasoning.stopped","thought":""}

data: {"type":"response.reasoning.started"}

data: {"type":"response.output_text.delta","delta":"Hi"}

data: {"type":"response.completed"}"#;
    assert_eq!(
        capture(body, Format::Stream, true),
        ("Hi\n".into(), Ok(None))
    );
    let (json, result) = capture(body, Format::Json, true);
    result.unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap()["text"],
        "Hi"
    );
}

#[test]
fn the_first_thought_can_arrive_after_reasoning_starts() {
    let body = r#"data: {"type":"response.reasoning.started"}

data: {"type":"response.reasoning.search_queries","thought":"checking"}

data: {"type":"response.reasoning.stopped"}

data: {"type":"response.completed"}"#;
    assert_eq!(
        capture(body, Format::Text, true),
        ("<think>checking</think>\n".into(), Ok(None))
    );
}

#[test]
fn a_contradictory_snapshot_fails_without_replacing_streamed_text() {
    let body = r#"data: {"type":"response.output_text.delta","output_index":0,"delta":"cat"}

data: {"type":"response.output_text.done","item_id":"m","text":"car"}

data: {"type":"response.output_text.delta","item_id":"n","delta":"queued"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m"}]}}"#;
    let error = "The Perplexity API returned conflicting text for the same answer segment";
    assert_eq!(
        capture(body, Format::Stream, false),
        ("cat".into(), Err(error.into()))
    );
    assert_eq!(
        capture(body, Format::Json, false),
        ("".into(), Err(error.into()))
    );
}

#[test]
fn a_shorter_snapshot_is_not_a_contradiction() {
    let body = r#"data: {"type":"response.output_text.delta","item_id":"m","delta":"hel"}

data: {"type":"response.output_text.delta","item_id":"m","delta":"lo"}

data: {"type":"response.output_text.done","item_id":"m","text":"hell"}

data: {"type":"response.completed","response":{"output":[{"type":"message","id":"m","content":[{"type":"output_text","text":"hello!"}]}]}}"#;
    assert_eq!(
        capture(body, Format::Stream, false),
        ("hello!\n".into(), Ok(None))
    );
}

#[test]
fn cache_read_cost_allows_null_but_input_cost_requires_a_number_when_present() {
    let optional = r#"data: {"type":"response.completed","response":{"output":[],"usage":{"input_tokens":1,"output_tokens":1,"cost":{"cache_read_cost":null}}}}"#;
    let (json, result) = capture(optional, Format::Json, false);
    result.unwrap();
    let report: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        report.pointer("/providerMetadata/perplexity/cost/cacheReadCost"),
        Some(&serde_json::Value::Null)
    );

    let invalid = r#"data: {"type":"response.completed","response":{"output":[],"usage":{"input_tokens":1,"output_tokens":1,"cost":{"input_cost":null}}}}"#;
    assert_eq!(
        capture(invalid, Format::Json, false).1.unwrap_err(),
        "Unexpected event from the Perplexity API: ✖ Invalid input: expected number, received null\n  → at response.usage.cost.input_cost"
    );
}
