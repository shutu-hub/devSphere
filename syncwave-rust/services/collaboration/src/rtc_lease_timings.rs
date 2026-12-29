use serde::Serialize;
use std::{cell::Cell, future::Future, time::Instant};

tokio::task_local! {
    static TIMINGS: Cell<LeaseAuthorityTimings>;
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct LeaseAuthorityTimings {
    pool: Option<StageTiming>,
    database: Option<StageTiming>,
    identity: Option<StageTiming>,
}

#[derive(Clone, Copy, Serialize)]
struct StageTiming {
    elapsed_us: u64,
    completed: bool,
}

pub(crate) enum Stage {
    Pool,
    Database,
    Identity,
}

struct Observation {
    stage: Stage,
    started: Instant,
    completed: bool,
}

impl Drop for Observation {
    fn drop(&mut self) {
        let _ = TIMINGS.try_with(|timings| {
            let mut report = timings.get();
            let entry = StageTiming {
                elapsed_us: self.started.elapsed().as_micros() as u64,
                completed: self.completed,
            };
            match self.stage {
                Stage::Pool => report.pool = Some(entry),
                Stage::Database => report.database = Some(entry),
                Stage::Identity => report.identity = Some(entry),
            }
            timings.set(report);
        });
    }
}

pub async fn observe<T>(request: impl Future<Output = T>) -> (T, LeaseAuthorityTimings) {
    TIMINGS
        .scope(Cell::default(), async {
            let response = request.await;
            (response, TIMINGS.with(Cell::get))
        })
        .await
}

pub(crate) async fn measure<T>(stage: Stage, work: impl Future<Output = T>) -> T {
    let Ok(mut observation) = TIMINGS.try_with(|_| Observation {
        stage,
        started: Instant::now(),
        completed: false,
    }) else {
        return work.await;
    };
    let result = work.await;
    observation.completed = true;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn completed_and_cancelled_authority_work_keep_separate_samples() {
        let (_, report) = observe(async {
            measure(Stage::Database, std::future::ready(())).await;
            tokio::select! {
                biased;
                _ = measure(Stage::Identity, std::future::pending::<()>()) => unreachable!(),
                _ = std::future::ready(()) => {}
            };
        })
        .await;
        assert!(report.database.unwrap().completed);
        assert!(!report.identity.unwrap().completed);
    }
}
