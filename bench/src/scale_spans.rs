use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use anyhow::{Context as _, Result};
use tracing::span::{Attributes, Id};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::registry::{LookupSpan, Registry};
use tracing_subscriber::util::SubscriberInitExt;

use crate::PEAK;

const MB: f64 = 1024.0 * 1024.0;

fn mb(bytes: usize) -> f64 {
    bytes as f64 / MB
}

struct SpanCost {
    name: &'static str,
    ms: f64,
    peak_growth: usize,
}

struct Opened {
    start: Instant,
    heap_at_start: usize,
    peak_seen: usize,
}

// The allocator keeps a single peak. A span resets it when it opens, so every enclosing span
// and the stage first take in the peak reached so far, and a closing span hands its own up.
#[derive(Default)]
pub struct Recorder {
    closed: Mutex<Vec<SpanCost>>,
    stage_peak: AtomicUsize,
}

struct SpanCosts(Arc<Recorder>);

impl<S> Layer<S> for SpanCosts
where
    S: tracing::Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_new_span(&self, _: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let Some(span) = context.span(id) else {
            return;
        };
        let peak = PEAK.peak_usage();
        for outer in span.scope().skip(1) {
            if let Some(opened) = outer.extensions_mut().get_mut::<Opened>() {
                opened.peak_seen = opened.peak_seen.max(peak);
            }
        }
        self.0.stage_peak.fetch_max(peak, Ordering::Relaxed);
        PEAK.reset_peak_usage();
        span.extensions_mut().insert(Opened {
            start: Instant::now(),
            heap_at_start: PEAK.current_usage(),
            peak_seen: 0,
        });
    }

    fn on_close(&self, id: Id, context: Context<'_, S>) {
        let Some(span) = context.span(&id) else {
            return;
        };
        let Some(opened) = span.extensions_mut().remove::<Opened>() else {
            return;
        };
        let peak = opened.peak_seen.max(PEAK.peak_usage());
        if let Some(parent) = span.parent()
            && let Some(outer) = parent.extensions_mut().get_mut::<Opened>()
        {
            outer.peak_seen = outer.peak_seen.max(peak);
        }
        self.0.stage_peak.fetch_max(peak, Ordering::Relaxed);
        self.0
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(SpanCost {
                name: span.name(),
                ms: opened.start.elapsed().as_secs_f64() * 1000.0,
                peak_growth: peak.saturating_sub(opened.heap_at_start),
            });
    }
}

pub fn install() -> Result<Arc<Recorder>> {
    let recorder = Arc::new(Recorder::default());
    Registry::default()
        .with(SpanCosts(Arc::clone(&recorder)).with_filter(LevelFilter::INFO))
        .try_init()
        .context("installing the span cost layer")?;
    Ok(recorder)
}

pub struct Stage<'a> {
    recorder: &'a Recorder,
    name: &'static str,
    start: Instant,
    heap_before: usize,
}

impl Recorder {
    fn take_closed(&self) -> Vec<SpanCost> {
        std::mem::take(&mut *self.closed.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn closed_names(&self) -> Vec<&'static str> {
        let closed = self.closed.lock().unwrap_or_else(PoisonError::into_inner);
        closed.iter().map(|cost| cost.name).collect()
    }

    pub fn begin(&self, name: &'static str) -> Stage<'_> {
        self.take_closed();
        PEAK.reset_peak_usage();
        self.stage_peak.store(0, Ordering::Relaxed);
        Stage {
            recorder: self,
            name,
            start: Instant::now(),
            heap_before: PEAK.current_usage(),
        }
    }
}

impl Stage<'_> {
    pub fn end(self, extra: &str) {
        let ms = self.start.elapsed().as_secs_f64() * 1000.0;
        let peak = self
            .recorder
            .stage_peak
            .load(Ordering::Relaxed)
            .max(PEAK.peak_usage());
        println!(
            "stage={} ms={ms:.1} heap_before_mb={:.0} heap_after_mb={:.0} heap_peak_growth_mb={:.0} {extra}",
            self.name,
            mb(self.heap_before),
            mb(PEAK.current_usage()),
            mb(peak.saturating_sub(self.heap_before)),
        );
        for (name, count, total_ms, peak_growth) in by_name(self.recorder.take_closed()) {
            println!(
                "  span={name} count={count} ms={total_ms:.1} heap_peak_growth_mb={:.0}",
                mb(peak_growth)
            );
        }
    }
}

fn by_name(costs: Vec<SpanCost>) -> Vec<(&'static str, usize, f64, usize)> {
    let mut summary: Vec<(&'static str, usize, f64, usize)> = Vec::new();
    for cost in costs {
        match summary.iter_mut().find(|(name, ..)| *name == cost.name) {
            Some((_, count, ms, peak)) => {
                *count += 1;
                *ms += cost.ms;
                *peak = (*peak).max(cost.peak_growth);
            }
            None => summary.push((cost.name, 1, cost.ms, cost.peak_growth)),
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(name: &'static str, ms: f64, peak_growth: usize) -> SpanCost {
        SpanCost {
            name,
            ms,
            peak_growth,
        }
    }

    #[test]
    fn spans_of_one_name_add_their_time_and_keep_the_largest_growth() {
        let summary = by_name(vec![
            cost("filter_scan", 2.0, 10),
            cost("filter_recalc", 5.0, 40),
            cost("filter_scan", 3.0, 30),
        ]);
        assert_eq!(
            summary,
            vec![("filter_scan", 2, 5.0, 30), ("filter_recalc", 1, 5.0, 40)]
        );
    }
}
