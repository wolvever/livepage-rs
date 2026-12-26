// Write opt-in stage timings only to stderr. Never print paths, URLs or source.
use std::time::Instant;

pub(crate) struct Startup(Option<Instant>);

impl Startup {
    pub(crate) fn start() -> Self {
        Self(
            (std::env::var_os("LIVEPAGE_PROFILE").as_deref() == Some("1".as_ref()))
                .then(Instant::now),
        )
    }

    pub(crate) fn mark(&mut self, name: &str) {
        if let Some(previous) = &mut self.0 {
            eprintln!(
                "livepage {name} {:.2} ms",
                previous.elapsed().as_secs_f64() * 1000.
            );
            *previous = Instant::now();
        }
    }
}
