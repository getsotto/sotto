//! Text request and response codec for the Anthropic Messages API.

use serde_json::{json, Value};

pub(crate) fn body(model: &str, input: &str, max_output_tokens: u32) -> Value {
    json!({
        "model": model,
        "max_tokens": max_output_tokens,
        "stream": false,
        "messages": [{"role": "user", "content": input}],
    })
}

pub(crate) fn text(response: &Value) -> Option<String> {
    if response.get("type")?.as_str()? != "message"
        || response.get("role")?.as_str()? != "assistant"
        || !matches!(
            response.get("stop_reason")?.as_str()?,
            "end_turn" | "max_tokens"
        )
    {
        return None;
    }

    let content = response.get("content")?.as_array()?;
    if content.is_empty() {
        return None;
    }

    let mut output = String::new();
    for block in content {
        if block.get("type")?.as_str()? != "text" {
            return None;
        }
        output.push_str(block.get("text")?.as_str()?);
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(content: Value) -> Value {
        json!({
            "type": "message",
            "role": "assistant",
            "stop_reason": "end_turn",
            "content": content,
        })
    }

    #[test]
    fn encodes_a_single_user_message() {
        assert_eq!(
            body("fixture-model", "First line\nSecond line", 37),
            json!({
                "model": "fixture-model",
                "max_tokens": 37,
                "stream": false,
                "messages": [{"role": "user", "content": "First line\nSecond line"}],
            }),
        );
    }

    #[test]
    fn joins_text_blocks_and_omits_response_metadata() {
        let mut response = message(json!([
            {"type": "text", "text": "first\n", "citations": [{"cited_text": "fixture citation"}]},
            {"type": "text", "text": "second"},
        ]));
        response["id"] = json!("fixture message ID");
        response["model"] = json!("fixture model");
        response["usage"] = json!({"output_tokens": 4});

        assert_eq!(text(&response).as_deref(), Some("first\nsecond"));
        response["stop_reason"] = json!("max_tokens");
        assert_eq!(text(&response).as_deref(), Some("first\nsecond"));
    }

    #[test]
    fn rejects_invalid_message_envelopes() {
        assert_eq!(text(&json!(null)), None);
        assert_eq!(
            text(&json!({"type": "error", "error": {"message": "fixture error"}})),
            None
        );

        for (field, invalid) in [
            ("type", json!("error")),
            ("role", json!("user")),
            ("stop_reason", json!("tool_use")),
            ("stop_reason", json!("stop_sequence")),
            ("stop_reason", Value::Null),
        ] {
            let mut response = message(json!([{"type": "text", "text": "fixture"}]));
            response[field] = invalid;
            assert_eq!(text(&response), None, "{response}");
        }
    }

    #[test]
    fn rejects_malformed_and_non_text_content() {
        for content in [
            json!("plain content"),
            json!([]),
            json!([null]),
            json!([{"text": "missing type"}]),
            json!([{"type": "text"}]),
            json!([{"type": "text", "text": 42}]),
            json!([{"type": "text", "text": "valid"}, {"type": "tool_use", "name": "fixture"}]),
            json!([{"type": "thinking", "text": "fixture"}]),
        ] {
            let response = message(content);
            assert_eq!(text(&response), None, "{response}");
        }
    }
}
