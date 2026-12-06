// SPDX-License-Identifier: Apache-2.0
//! Work going on in the background, as the status bar shows it: what is
//! running and, where known, how far along it is. JetBrains IDEs show the
//! same at the right of their status bar, so the window never looks idle
//! while something is still happening.

use super::{App, EnvJob, RunStatus, SessionStatus, TabContent};

/// One piece of background work.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Job {
    /// What it is doing, as a short phrase ("Running explore.py").
    pub title: String,
    /// How far along it is, `0..=1`, when that is known.
    pub progress: Option<f32>,
}

impl Job {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            progress: None,
        }
    }
}

impl App {
    /// The work going on now, the longest-lived first.
    pub(crate) fn background(&self) -> Vec<Job> {
        let mut jobs = Vec::new();
        match &self.env_job {
            Some(EnvJob::Locking) => jobs.push(Job::new("Solving environment")),
            Some(EnvJob::Installing(p)) => jobs.push(Job {
                title: "Installing packages".to_owned(),
                progress: (p.total > 0).then(|| ratio(p.linked, p.total)),
            }),
            None => {}
        }
        if let Some(run) = self.run.as_ref().filter(|r| r.status == RunStatus::Running) {
            jobs.push(Job::new(format!("Running {}", run.target.title())));
        }
        for s in self.consoles.iter() {
            let name = s.lang.name();
            if s.status == SessionStatus::Starting {
                jobs.push(Job::new(format!("Starting {name}")));
            } else if s.is_busy() {
                jobs.push(Job::new(format!("Running in the {name} Console")));
            }
        }
        if self.indexing {
            jobs.push(Job::new("Indexing columns"));
        }
        if self.nav.is_reading() {
            jobs.push(Job::new("Searching files"));
        }
        if self.sql.is_waiting()
            || self
                .results
                .iter()
                .any(|t| matches!(t.content, TabContent::Loading))
        {
            jobs.push(Job::new("Running query"));
        }
        for tab in &self.tabs {
            if matches!(tab.content, TabContent::Loading) {
                jobs.push(Job::new(format!("Opening {}", tab.title)));
            }
        }
        for tab in self.tabs.iter().chain(&self.results) {
            if let TabContent::Table(t) = &tab.content
                && t.filter.running
            {
                jobs.push(Job::new(format!("Filtering {}", tab.title)));
            }
        }
        jobs
    }

    /// Notes when background work begins and when all is quiet again.
    pub(super) fn track_busy(&mut self) {
        let busy = !self.background().is_empty();
        if busy != self.motions.busy_since.is_some() {
            self.motions.busy_since = busy.then_some(self.now);
        }
    }
}

/// `done` of `total` as a fraction.
#[expect(
    clippy::cast_precision_loss,
    reason = "package counts are far below f32's exact range"
)]
fn ratio(done: usize, total: usize) -> f32 {
    (done as f32 / total as f32).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use dataworks_env::Progress;

    use super::*;
    use crate::app::Run;
    use crate::app::run::RunTarget;
    use crate::app::tests::app;
    use crate::args::Args;

    #[test]
    fn quiet_until_something_runs() {
        let mut a = app(Args::default());
        assert!(a.background().is_empty(), "nothing yet");
        a.run = Some(Run {
            target: RunTarget::File("explore.py".into()),
            lines: Vec::new(),
            status: RunStatus::Running,
            started: Instant::now(),
            command: None,
            handle: None,
        });
        a.indexing = true;
        let titles: Vec<String> = a.background().into_iter().map(|j| j.title).collect();
        assert_eq!(titles, ["Running explore.py", "Indexing columns"]);
        if let Some(run) = &mut a.run {
            run.status = RunStatus::Stopped;
        }
        a.indexing = false;
        assert!(a.background().is_empty(), "a stopped run is not work");
    }

    #[test]
    fn sessions_say_their_language() {
        use crate::app::{Lang, Session};
        let mut a = app(Args::default());
        a.consoles.r = Some(Session::new(Lang::R));
        let mut python = Session::new(Lang::Python);
        python.status = SessionStatus::Ready;
        python.running = 1;
        a.consoles.python = Some(python);
        let titles: Vec<String> = a.background().into_iter().map(|j| j.title).collect();
        assert_eq!(titles, ["Running in the Python Console", "Starting R"]);
    }

    #[test]
    fn installs_say_how_far_along_they_are() {
        let mut a = app(Args::default());
        a.env_job = Some(EnvJob::Installing(Progress {
            fetched: 4,
            linked: 3,
            total: 12,
        }));
        assert_eq!(
            a.background(),
            [Job {
                title: "Installing packages".to_owned(),
                progress: Some(0.25),
            }]
        );
        a.env_job = Some(EnvJob::Installing(Progress {
            fetched: 0,
            linked: 0,
            total: 0,
        }));
        assert_eq!(a.background()[0].progress, None, "nothing to count yet");
        a.env_job = Some(EnvJob::Locking);
        assert_eq!(a.background()[0].title, "Solving environment");
    }
}
