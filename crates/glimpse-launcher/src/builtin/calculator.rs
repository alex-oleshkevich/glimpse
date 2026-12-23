use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gettextrs::gettext;

use super::rates::Rates;
use crate::host::{ActionSpec, Effect, Kind, Manifest, Plugin, Query, RowSpec, Sink};

pub const DEADLINE: Duration = Duration::from_millis(100);

pub struct Calculator {
    rates: Rates,
}

impl Calculator {
    pub fn new() -> Self {
        Self {
            rates: Rates::new(),
        }
    }

    async fn value(&self, expression: &str, missed: Arc<AtomicBool>) -> Option<String> {
        let handler = self.rates.handler(missed);
        let expression = expression.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut context = fend_core::Context::new();
            context.set_exchange_rate_handler_v2(handler);
            evaluate(&expression, DEADLINE, &context)
        })
        .await
        .ok()
        .flatten()
    }
}

impl Default for Calculator {
    fn default() -> Self {
        Self::new()
    }
}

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

pub fn evaluate(
    expression: &str,
    deadline: Duration,
    context: &fend_core::Context,
) -> Option<String> {
    let result = fend_core::evaluate_preview_with_interrupt(
        expression,
        context,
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
        let missed = Arc::new(AtomicBool::new(false));
        let mut value = self.value(&expression, missed.clone()).await;
        if missed.load(Ordering::Relaxed) && self.rates.ensure().await {
            value = self.value(&expression, missed).await;
        }
        let rows = value.map(|value| row(&expression, value));
        sink.answer(&query, rows.into_iter().collect());
    }
}

#[cfg(test)]
#[path = "../../tests/unit/builtin/calculator.rs"]
pub(crate) mod tests;
