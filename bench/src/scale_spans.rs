use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Instant;

use anyhow::{Result, anyhow, bail};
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
    peak_seen: Arc<AtomicUsize>,
}

// The allocator keeps a single peak. A span resets it when it opens, so every span still
// open, on any thread, and the stage first take in the peak reached so far, and a closing
// span hands the ones still open only the peak since the last reset: what it saw before
// that, a span opened later never lived through.
#[derive(Default)]
pub struct Recorder {
    closed: Mutex<Vec<SpanCost>>,
    open: Mutex<Vec<Arc<AtomicUsize>>>,
    stage_peak: AtomicUsize,
}

// The layer stays installed for the life of the process, so it records only while a
// Recording is alive: outside one, spans must not reset the allocator peak.
#[derive(Default)]
struct Active(RwLock<Option<Arc<Recorder>>>);

impl Active {
    fn recorder(&self) -> Option<Arc<Recorder>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn start(&self, recorder: Arc<Recorder>) -> Result<()> {
        let mut slot = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            bail!("a span recording is already running");
        }
        *slot = Some(recorder);
        Ok(())
    }

    fn stop(&self) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

struct SpanCosts(Arc<Active>);

impl<S> Layer<S> for SpanCosts
where
    S: tracing::Subscriber + for<'lookup> LookupSpan<'lookup>,
{
    fn on_new_span(&self, _: &Attributes<'_>, id: &Id, context: Context<'_, S>) {
        let Some(recorder) = self.0.recorder() else {
            return;
        };
        let Some(span) = context.span(id) else {
            return;
        };
        let peak_seen = Arc::new(AtomicUsize::new(0));
        {
            let mut open = recorder.open.lock().unwrap_or_else(PoisonError::into_inner);
            let peak = PEAK.peak_usage();
            for seen in open.iter() {
                seen.fetch_max(peak, Ordering::Relaxed);
            }
            recorder.stage_peak.fetch_max(peak, Ordering::Relaxed);
            PEAK.reset_peak_usage();
            open.push(Arc::clone(&peak_seen));
        }
        span.extensions_mut().insert(Opened {
            start: Instant::now(),
            heap_at_start: PEAK.current_usage(),
            peak_seen,
        });
    }

    fn on_close(&self, id: Id, context: Context<'_, S>) {
        let Some(span) = context.span(&id) else {
            return;
        };
        let Some(opened) = span.extensions_mut().remove::<Opened>() else {
            return;
        };
        let Some(recorder) = self.0.recorder() else {
            return;
        };
        let peak = {
            let mut open = recorder.open.lock().unwrap_or_else(PoisonError::into_inner);
            open.retain(|seen| !Arc::ptr_eq(seen, &opened.peak_seen));
            let since_reset = PEAK.peak_usage();
            for seen in open.iter() {
                seen.fetch_max(since_reset, Ordering::Relaxed);
            }
            opened.peak_seen.load(Ordering::Relaxed).max(since_reset)
        };
        recorder.stage_peak.fetch_max(peak, Ordering::Relaxed);
        recorder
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

static GLOBAL: OnceLock<Result<Arc<Active>, String>> = OnceLock::new();

pub struct Recording {
    active: Arc<Active>,
    recorder: Arc<Recorder>,
}

impl Deref for Recording {
    type Target = Recorder;

    fn deref(&self) -> &Recorder {
        &self.recorder
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.active.stop();
    }
}

// The subscriber is global, not per thread, so the spans of the open stage's worker threads
// are recorded too.
pub fn install() -> Result<Recording> {
    let active = GLOBAL
        .get_or_init(|| {
            let active = Arc::new(Active::default());
            Registry::default()
                .with(SpanCosts(Arc::clone(&active)).with_filter(LevelFilter::INFO))
                .try_init()
                .map(|()| active)
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| anyhow!("installing the span cost layer: {error}"))?;
    let recorder = Arc::new(Recorder::default());
    active.start(Arc::clone(&recorder))?;
    Ok(Recording {
        active: Arc::clone(active),
        recorder,
    })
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
    use std::hint::black_box;

    use tracing::info_span;

    use super::*;

    const BLOCK: usize = 32 * 1024 * 1024;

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

    fn allocate_and_free() {
        drop(black_box(Vec::<u8>::with_capacity(BLOCK)));
    }

    fn record(work: impl FnOnce()) -> Vec<SpanCost> {
        let _peak = lock_peak();
        let recorder = Arc::new(Recorder::default());
        let active = Arc::new(Active::default());
        active.start(Arc::clone(&recorder)).unwrap();
        let subscriber = Registry::default().with(SpanCosts(active));
        tracing::subscriber::with_default(subscriber, work);
        recorder.take_closed()
    }

    fn growth(costs: &[SpanCost], name: &str) -> usize {
        costs
            .iter()
            .find(|cost| cost.name == name)
            .map(|cost| cost.peak_growth)
            .unwrap()
    }

    #[test]
    fn an_enclosing_span_keeps_the_peak_reached_before_a_child_opened() {
        let costs = record(|| {
            let _outer = info_span!("outer").entered();
            allocate_and_free();
            let _inner = info_span!("inner").entered();
        });
        assert!(growth(&costs, "outer") >= BLOCK);
        assert!(growth(&costs, "inner") < BLOCK / 2);
    }

    #[test]
    fn a_closing_span_hands_its_peak_to_its_parent_across_a_sibling() {
        let costs = record(|| {
            let _outer = info_span!("outer").entered();
            {
                let _first = info_span!("first").entered();
                allocate_and_free();
            }
            let _second = info_span!("second").entered();
        });
        assert!(growth(&costs, "first") >= BLOCK);
        assert!(growth(&costs, "second") < BLOCK / 2);
        assert!(growth(&costs, "outer") >= BLOCK);
    }

    #[test]
    fn a_span_on_another_thread_keeps_the_peak_of_a_span_still_open() {
        let costs = record(|| {
            let _outer = info_span!("outer").entered();
            allocate_and_free();
            let dispatch = tracing::dispatcher::get_default(Clone::clone);
            std::thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    let _worker = info_span!("worker").entered();
                });
            })
            .join()
            .unwrap();
        });
        assert!(growth(&costs, "outer") >= BLOCK);
        assert!(growth(&costs, "worker") < BLOCK / 2);
    }

    #[test]
    fn a_peak_travels_up_through_every_nesting_level() {
        let costs = record(|| {
            let _outer = info_span!("outer").entered();
            {
                let _middle = info_span!("middle").entered();
                let _inner = info_span!("inner").entered();
                allocate_and_free();
            }
            let _sibling = info_span!("sibling").entered();
        });
        assert!(growth(&costs, "inner") >= BLOCK);
        assert!(growth(&costs, "middle") >= BLOCK);
        assert!(growth(&costs, "outer") >= BLOCK);
        assert!(growth(&costs, "sibling") < BLOCK / 2);
    }

    #[test]
    fn a_peak_before_a_span_opened_is_not_attributed_to_it() {
        let costs = record(|| {
            let earlier = info_span!("earlier");
            earlier.in_scope(allocate_and_free);
            let later = info_span!("later");
            drop(earlier);
            drop(later);
        });
        assert!(growth(&costs, "earlier") >= BLOCK);
        assert!(growth(&costs, "later") < BLOCK / 2);
    }

    #[test]
    fn a_peak_reached_while_two_spans_overlap_belongs_to_both() {
        let costs = record(|| {
            let earlier = info_span!("earlier");
            let later = info_span!("later");
            later.in_scope(allocate_and_free);
            drop(earlier);
            drop(later);
        });
        assert!(growth(&costs, "earlier") >= BLOCK);
        assert!(growth(&costs, "later") >= BLOCK);
    }

    fn lock_peak() -> std::sync::MutexGuard<'static, ()> {
        crate::PEAK_LOCK
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn a_second_recording_after_the_first_ended_records_its_spans() {
        let _peak = lock_peak();
        drop(install().unwrap());
        let recording = install().unwrap();
        {
            let _work = info_span!("work").entered();
            allocate_and_free();
        }
        let costs = recording.take_closed();
        assert!(growth(&costs, "work") >= BLOCK);
    }

    #[test]
    fn a_recording_cannot_start_while_another_runs() {
        let _peak = lock_peak();
        let _first = install().unwrap();
        assert!(install().is_err());
    }

    #[test]
    fn spans_outside_a_recording_leave_the_peak_alone() {
        let _peak = lock_peak();
        drop(install().unwrap());
        allocate_and_free();
        let _outside = info_span!("outside").entered();
        assert!(PEAK.peak_usage() >= BLOCK);
    }
}
