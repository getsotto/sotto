//! Text request and response codec for the OpenAI Responses API.

use serde_json::{json, Value};

pub(crate) fn body(model: &str, input: &str, max_output_tokens: u32) -> Value {
    json!({
        "model": model,
        "input": input,
        "max_output_tokens": max_output_tokens,
        "store": false,
        "stream": false,
    })
}

pub(crate) fn text(response: &Value) -> Option<String> {
    if response.get("object")?.as_str()? != "response"
        || response.get("status")?.as_str()? != "completed"
        || response.get("error").is_some_and(|error| !error.is_null())
        || response
            .get("incomplete_details")
            .is_some_and(|details| !details.is_null())
    {
        return None;
    }

    let mut output = None::<String>;
    for item in response.get("output")?.as_array()? {
        match item.get("type")?.as_str()? {
            "reasoning" => continue,
            "message" => {}
            _ => return None,
        }
        if item.get("status")?.as_str()? != "completed"
            || item.get("role")?.as_str()? != "assistant"
        {
            return None;
        }
        let content = item.get("content")?.as_array()?;
        if content.is_empty() {
            return None;
        }
        for block in content {
            if block.get("type")?.as_str()? != "output_text" {
                return None;
            }
            output
                .get_or_insert_with(String::new)
                .push_str(block.get("text")?.as_str()?);
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(output: Value) -> Value {
        json!({
            "object": "response",
            "status": "completed",
            "error": null,
            "incomplete_details": null,
            "output": output,
        })
    }

    fn message(content: Value) -> Value {
        json!({"type": "message", "status": "completed", "role": "assistant", "content": content})
    }

    #[test]
    fn encodes_a_non_streaming_request() {
        assert_eq!(
            body("fixture-model", "First line\nSecond line", 37),
            json!({
                "model": "fixture-model",
                "input": "First line\nSecond line",
                "max_output_tokens": 37,
                "store": false,
                "stream": false,
            }),
        );
    }

    #[test]
    fn joins_assistant_text_and_ignores_reasoning_and_metadata() {
        let mut response = response(json!([
            {"type": "reasoning", "summary": [{"type": "summary_text", "text": "fixture reasoning"}]},
            message(json!([
                {"type": "output_text", "text": "first\n", "annotations": [{"title": "fixture citation"}]},
                {"type": "output_text", "text": "second"},
            ])),
            message(json!([{"type": "output_text", "text": " third"}])),
        ]));
        response["id"] = json!("fixture response ID");
        response["metadata"] = json!({"fixture": "hidden"});

        assert_eq!(text(&response).as_deref(), Some("first\nsecond third"));
    }

    #[test]
    fn rejects_invalid_response_envelopes() {
        assert_eq!(text(&json!(null)), None);
        assert_eq!(text(&json!({"error": {"message": "fixture error"}})), None);

        for (field, invalid) in [
            ("object", json!("error")),
            ("status", json!("incomplete")),
            ("status", json!("failed")),
            ("error", json!({"message": "fixture error"})),
            ("incomplete_details", json!({"reason": "max_output_tokens"})),
            ("output", json!({})),
        ] {
            let mut response = response(json!([message(
                json!([{"type": "output_text", "text": "fixture"}])
            ),]));
            response[field] = invalid;
            assert_eq!(text(&response), None, "{response}");
        }
    }

    #[test]
    fn rejects_unsupported_and_malformed_output() {
        let valid = message(json!([{"type": "output_text", "text": "fixture"}]));
        for invalid in [
            json!(null),
            json!({"type": "function_call", "name": "fixture"}),
            json!({"type": "unknown"}),
            json!({"type": "message", "status": "completed", "role": "user", "content": valid["content"]}),
            json!({"type": "message", "status": "incomplete", "role": "assistant", "content": valid["content"]}),
            message(json!("plain content")),
            message(json!([])),
            message(json!([{"type": "refusal", "refusal": "fixture"}])),
            message(json!([{"type": "output_text"}])),
            message(json!([{"type": "output_text", "text": 42}])),
        ] {
            let response = response(json!([valid, invalid]));
            assert_eq!(text(&response), None, "{response}");
        }
        assert_eq!(text(&response(json!([]))), None);
        assert_eq!(text(&response(json!([{"type": "reasoning"}]))), None);
    }
}
