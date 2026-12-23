use std::time::{Duration, Instant};

use gettextrs::gettext;

use crate::host::{ActionSpec, Effect, Kind, Manifest, Plugin, Query, RowSpec, Sink};

pub const DEADLINE: Duration = Duration::from_millis(100);

pub struct Calculator;

struct Deadline(Instant);

impl fend_core::Interrupt for Deadline {
    fn should_interrupt(&self) -> bool {
        Instant::now() >= self.0
    }
}

pub fn expression(text: &str) -> Option<&str> {
    let expression = match text.strip_prefix('=') {
        Some(rest) => rest.trim(),
        None if text.bytes().any(|byte| byte.is_ascii_digit()) => text.trim(),
        None => return None,
    };
    (!expression.is_empty()).then_some(expression)
}

pub fn evaluate(expression: &str, deadline: Duration) -> Option<String> {
    let context = fend_core::Context::new();
    let result = fend_core::evaluate_preview_with_interrupt(
        expression,
        &context,
        &Deadline(Instant::now() + deadline),
    );
    let value = result.get_main_result();
    (!value.is_empty()).then(|| value.to_owned())
}

fn row(expression: &str, value: String) -> RowSpec {
    RowSpec {
        actions: vec![
            ActionSpec::new(
                "copy-result",
                gettext("Copy result"),
                Effect::Copy(value.clone()),
            ),
            ActionSpec::new(
                "copy-expression",
                gettext("Copy expression"),
                Effect::Copy(expression.to_owned()),
            ),
        ],
        ..RowSpec::new(
            "answer",
            Kind::Answer {
                value: value.clone(),
                copy: value,
            },
            expression,
        )
    }
}

impl Plugin for Calculator {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "calculator",
            title: gettext("Calculator"),
            icon: "accessories-calculator-symbolic".to_owned(),
            prefix: Some("="),
            priority: 90,
            global: true,
        }
    }

    async fn query(&self, query: Query, sink: Sink) {
        let Some(expression) = expression(&query.text).map(str::to_owned) else {
            return sink.answer(&query, Vec::new());
        };
        let asked = expression.clone();
        let value = tokio::task::spawn_blocking(move || evaluate(&asked, DEADLINE))
            .await
            .ok()
            .flatten();
        let rows = value.map(|value| row(&expression, value));
        sink.answer(&query, rows.into_iter().collect());
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/calculator.rs"]
pub(crate) mod tests;
