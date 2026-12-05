use tokio::time::{Duration, Instant};

use super::context::{ContextMeasurement, ContextUsageBreakdown};
use crate::conversation::memory::text_token_count;
use crate::llm::{ToolCallDelta, ToolCallRequest};

#[derive(Clone, Copy, Debug)]
pub(super) struct SampleOutputTokens {
    tokens: u32,
    measurement: ContextMeasurement,
}

impl SampleOutputTokens {
    pub(super) fn apply(self, context: &mut ContextUsageBreakdown) {
        context.sample_output_tokens = (self.tokens > 0).then_some(self.tokens);
        if self.tokens > 0
            && context
                .measurement
                .is_some_and(|input| input != self.measurement)
        {
            context.measurement = Some(ContextMeasurement::ProviderPlusEstimate);
        }
    }
}

#[derive(Default)]
struct TextCursor {
    bytes: usize,
    reported_bytes: usize,
    tokens: u32,
}

impl TextCursor {
    fn count(&mut self, model: &str, text: &str) -> u32 {
        if let Some(suffix) = text.get(self.bytes..) {
            if !suffix.is_empty() {
                self.tokens = self
                    .tokens
                    .saturating_add(text_token_count(Some(model), suffix));
            }
        } else {
            self.tokens = text_token_count(Some(model), text);
        }
        self.bytes = text.len();
        self.tokens
    }

    fn skip(&mut self, text: &str) {
        self.reported_bytes = text.len();
        self.rewind_to_reading();
    }

    fn rewind_to_reading(&mut self) {
        self.bytes = self.reported_bytes;
        self.tokens = 0;
    }
}

/// One physical request. Between provider readings tokenize only text appended
/// since the previous observation, without a second copy of the response.
#[derive(Default)]
pub(super) struct StreamingOutput {
    thinking: TextCursor,
    answer: TextCursor,
    arguments: Vec<TextCursor>,
    reported: Option<u32>,
    published_at: Option<Instant>,
}

impl StreamingOutput {
    pub(super) fn publication_due(&mut self) -> bool {
        let now = Instant::now();
        if self
            .published_at
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(1))
        {
            return false;
        }
        self.published_at = Some(now);
        true
    }

    fn argument_revision(
        &self,
        calls: &[ToolCallRequest],
        delta: &ToolCallDelta,
    ) -> Option<(usize, bool)> {
        if !delta.arguments_delta.is_snapshot() || delta.arguments_delta.is_empty() {
            return None;
        }
        let (index, call) = super::resolve_delta_target(calls, delta).or_else(|| {
            // The provider may first reveal a durable id on this snapshot.
            let index = delta.index? as usize;
            let call = calls.get(index)?;
            call.id.is_empty().then_some((index, call))
        })?;
        let cursor = self.arguments.get(index)?;
        if delta
            .arguments_delta
            .starts_with(call.arguments.get(..cursor.bytes)?)
        {
            return None;
        }
        let reported_prefix = call.arguments.get(..cursor.reported_bytes)?;
        Some((index, !delta.arguments_delta.starts_with(reported_prefix)))
    }

    pub(super) fn accumulate_tool_call(
        &mut self,
        calls: &mut Vec<ToolCallRequest>,
        delta: &ToolCallDelta,
    ) -> bool {
        let revision = self.argument_revision(calls, delta);
        if !super::accumulate_tool_call(calls, delta) {
            return false;
        }
        let Some((index, revised_reported_prefix)) = revision else {
            return true;
        };
        if revised_reported_prefix {
            // A whole-object revision may replace bytes inside a measured
            // prefix. Re-estimate this sample until the next provider reading.
            *self = Self {
                published_at: self.published_at,
                ..Self::default()
            };
        } else {
            self.arguments[index].rewind_to_reading();
        }
        true
    }

    pub(super) fn observe(
        &mut self,
        reported: u32,
        thinking: &str,
        answer: &str,
        calls: &[ToolCallRequest],
    ) {
        self.reported = Some(reported);
        self.thinking.skip(thinking);
        self.answer.skip(answer);
        self.arguments.resize_with(calls.len(), TextCursor::default);
        for (cursor, call) in self.arguments.iter_mut().zip(calls) {
            cursor.skip(&call.arguments);
        }
    }

    pub(super) fn output(
        &mut self,
        model: &str,
        thinking: &str,
        answer: &str,
        calls: &[ToolCallRequest],
    ) -> SampleOutputTokens {
        let mut estimated = self
            .thinking
            .count(model, thinking)
            .saturating_add(self.answer.count(model, answer));
        self.arguments.resize_with(calls.len(), TextCursor::default);
        for (cursor, call) in self.arguments.iter_mut().zip(calls) {
            estimated = estimated.saturating_add(cursor.count(model, &call.arguments));
        }
        SampleOutputTokens {
            tokens: self.reported.unwrap_or_default().saturating_add(estimated),
            measurement: match (self.reported, estimated) {
                (None, _) => ContextMeasurement::Estimated,
                (Some(_), 0) => ContextMeasurement::Provider,
                (Some(_), _) => ContextMeasurement::ProviderPlusEstimate,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ToolCallArgumentsDelta;

    #[test]
    fn provider_readings_anchor_subsequent_text_and_tool_snapshots() {
        let model = "qwen4-35b-a3b";
        let thinking = "正在检查";
        let mut meter = StreamingOutput::default();
        let mut calls = Vec::new();
        meter.observe(500, thinking, "", &calls);
        let mut delta = ToolCallDelta {
            id: "call".into(),
            name: Some("search".into()),
            arguments_delta: ToolCallArgumentsDelta::snapshot(r#"{"q":"first"}"#.into()),
            index: Some(0),
            thought_signature: None,
        };
        assert!(meter.accumulate_tool_call(&mut calls, &delta));
        let args = text_token_count(Some(model), &calls[0].arguments);
        let live = meter.output(model, thinking, "ok", &calls);
        assert_eq!(
            live.tokens,
            500 + text_token_count(Some(model), "ok") + args
        );
        assert_eq!(live.measurement, ContextMeasurement::ProviderPlusEstimate);

        delta.arguments_delta = ToolCallArgumentsDelta::snapshot(r#"{"q":"second"}"#.into());
        assert!(meter.accumulate_tool_call(&mut calls, &delta));
        let revised_tail = meter.output(model, thinking, "ok", &calls);
        assert_eq!(
            revised_tail.tokens,
            500 + text_token_count(Some(model), "ok")
                + text_token_count(Some(model), &calls[0].arguments)
        );

        meter.observe(510, thinking, "ok", &calls);
        assert!(meter.accumulate_tool_call(&mut calls, &delta));
        let repeated = meter.output(model, thinking, "ok", &calls);
        assert_eq!(repeated.tokens, 510);
        assert_eq!(repeated.measurement, ContextMeasurement::Provider);

        delta.arguments_delta = ToolCallArgumentsDelta::snapshot(r#"{"q":"替换"}"#.into());
        assert!(meter.accumulate_tool_call(&mut calls, &delta));
        let revised = meter.output(model, thinking, "ok", &calls);
        let expected = [thinking, "ok", &calls[0].arguments]
            .iter()
            .map(|s| text_token_count(Some(model), s))
            .sum::<u32>();
        assert_eq!(revised.tokens, expected);
        assert_eq!(revised.measurement, ContextMeasurement::Estimated);
        meter.observe(515, thinking, "ok", &calls);
        assert_eq!(meter.output(model, thinking, "ok", &calls).tokens, 515);
    }
}
