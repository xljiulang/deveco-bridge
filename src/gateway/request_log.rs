use crate::logging::Logger;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

const MAX_MODEL_LENGTH: usize = 80;

pub(super) struct RequestLog {
    logger: Arc<Logger>,
    protocol: &'static str,
    model: String,
    stream: bool,
    started: Instant,
    announced: bool,
    finished: bool,
    reason: Option<String>,
}

impl RequestLog {
    pub(super) fn new(logger: Arc<Logger>, protocol: &'static str) -> Self {
        Self {
            logger,
            protocol,
            model: "unknown".to_string(),
            stream: false,
            started: Instant::now(),
            announced: false,
            finished: false,
            reason: None,
        }
    }

    pub(super) fn identify(&mut self, model: &str, stream: bool) {
        if self.announced {
            return;
        }
        self.model = safe_log_value(model);
        self.stream = stream;
    }

    pub(super) fn announce(&mut self) {
        if self.announced {
            return;
        }
        self.announced = true;
        self.logger.log(
            "info",
            format!(
                "gateway request started; protocol={} model={} stream={}",
                self.protocol, self.model, self.stream
            ),
        );
    }

    pub(super) fn set_failure_reason(&mut self, reason: &str) {
        if !self.finished {
            self.reason = Some(safe_log_value(reason));
        }
    }

    pub(super) fn record_queue_wait(&self, waited: Duration) {
        if !self.announced || waited < Duration::from_millis(1) {
            return;
        }
        self.logger.log(
            "info",
            format!(
                "gateway request queued; protocol={} model={} stream={} waited={}ms",
                self.protocol,
                self.model,
                self.stream,
                waited.as_millis()
            ),
        );
    }

    pub(super) fn finish(&mut self, status: Option<u16>, result: &str) {
        if self.finished {
            return;
        }
        self.finished = true;
        let elapsed_ms = self.started.elapsed().as_millis();
        let status = status
            .map(|status| format!(" status={status}"))
            .unwrap_or_default();

        if result == "completed" && self.announced {
            self.logger.log(
                "info",
                format!(
                    "gateway request completed; protocol={} model={} stream={}{} result={} elapsed={}ms",
                    self.protocol, self.model, self.stream, status, result, elapsed_ms
                ),
            );
        } else if result == "client_disconnected" {
            self.logger.log(
                "warn",
                format!(
                    "gateway request interrupted; protocol={} model={} stream={}{} result={} elapsed={}ms",
                    self.protocol, self.model, self.stream, status, result, elapsed_ms
                ),
            );
        } else {
            let identity = if self.announced || self.model != "unknown" {
                format!(" model={} stream={}", self.model, self.stream)
            } else {
                String::new()
            };
            let reason = self
                .reason
                .as_ref()
                .map(|reason| format!(" reason={reason}"))
                .unwrap_or_default();
            self.logger.log(
                "warn",
                format!(
                    "gateway request failed; protocol={}{}{} result={} elapsed={}ms{}",
                    self.protocol, identity, status, result, elapsed_ms, reason
                ),
            );
        }
    }
}

impl Drop for RequestLog {
    fn drop(&mut self) {
        if !self.finished {
            self.finish(None, "failed");
        }
    }
}

fn safe_log_value(value: &str) -> String {
    let mut value = value.chars().take(MAX_MODEL_LENGTH).collect::<String>();
    value = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | '/' | ':')
            {
                character
            } else {
                '_'
            }
        })
        .collect();
    if value.is_empty() {
        "unknown".to_string()
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_one_start_and_one_completed_record() {
        let logger = Arc::new(Logger::new(10));
        let mut request = RequestLog::new(Arc::clone(&logger), "chat");
        request.identify("GLM-5.3", true);
        request.announce();
        request.finish(Some(200), "completed");
        request.finish(Some(500), "failed");

        let messages = logger
            .recent(10)
            .into_iter()
            .map(|entry| entry.message)
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert_eq!(
            messages[0],
            "gateway request started; protocol=chat model=GLM-5.3 stream=true"
        );
        assert!(messages[1].starts_with(
            "gateway request completed; protocol=chat model=GLM-5.3 stream=true status=200 result=completed elapsed="
        ));
    }

    #[test]
    fn sanitizes_model_values_and_marks_client_disconnects() {
        let logger = Arc::new(Logger::new(10));
        let mut request = RequestLog::new(Arc::clone(&logger), "responses");
        request.identify("bad\nmodel secret", false);
        request.announce();
        request.finish(Some(200), "client_disconnected");

        let messages = logger
            .recent(10)
            .into_iter()
            .map(|entry| entry.message)
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[0].contains("model=bad_model_secret"));
        assert!(messages[1].starts_with(
            "gateway request interrupted; protocol=responses model=bad_model_secret stream=false status=200 result=client_disconnected"
        ));
    }

    #[test]
    fn appends_sanitized_failure_reason_after_elapsed() {
        let logger = Arc::new(Logger::new(10));
        let mut request = RequestLog::new(Arc::clone(&logger), "responses");
        request.identify("GLM-5.3", true);
        request.announce();
        request.set_failure_reason("rate limit\nexceeded");
        request.finish(Some(200), "failed");

        let messages = logger
            .recent(10)
            .into_iter()
            .map(|entry| entry.message)
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert!(messages[1].starts_with(
            "gateway request failed; protocol=responses model=GLM-5.3 stream=true status=200 result=failed elapsed="
        ));
        assert!(messages[1].ends_with(" reason=rate_limit_exceeded"));
    }
}
