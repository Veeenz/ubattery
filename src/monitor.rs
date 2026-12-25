//! Measures in the background and keeps the latest report ready for the window.

use std::{
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, EventEmitter, Priority, Task};

use crate::{
    engine::{Engine, Period, Query, Report},
    mcp,
};

/// While the window is visible the numbers change often; otherwise it only has to keep counting.
const WATCHED: Duration = Duration::from_secs(2);
const UNWATCHED: Duration = Duration::from_secs(10);
/// The first power value takes two readings: the second one comes quickly.
const FIRST: Duration = Duration::from_secs(1);

/// What the menu bar icon and the alerts need, window open or not.
const GLANCE: Query = Query {
    period: Period::FiveMinutes,
    app: None,
};

pub struct Monitor {
    engine: Arc<OnceLock<Mutex<Engine>>>,
    history: PathBuf,
    query: Query,
    report: Option<Rc<Report>>,
    /// The running measurement, and whether it is the one for someone who watches the numbers.
    measuring: Option<(bool, Task<()>)>,
    asking: Task<()>,
}

/// Sends the report of the last five minutes at every reading.
impl EventEmitter<Rc<Report>> for Monitor {}

impl Monitor {
    pub fn new(history: PathBuf) -> Self {
        // At the first launch there is no day to show yet.
        let period = if history.exists() {
            Period::Day
        } else {
            Period::FiveMinutes
        };
        Self {
            engine: Default::default(),
            history,
            query: Query { period, app: None },
            report: None,
            measuring: None,
            asking: Task::ready(()),
        }
    }

    /// From now on this copy answers the questions of the AIs.
    pub fn serve(&self) {
        mcp::serve(self.engine.clone(), &self.history);
    }

    pub fn query(&self) -> Query {
        self.query
    }

    pub fn report(&self) -> Option<Rc<Report>> {
        self.report.clone()
    }

    /// Measures right away and then keeps going; `watched` if a window is showing the numbers.
    pub fn measure(&mut self, watched: bool, cx: &mut Context<Self>) {
        if matches!(self.measuring, Some((now, _)) if now == watched) {
            return;
        }
        // When nobody is waiting, the efficiency cores are enough.
        let (pace, priority) = if watched {
            (WATCHED, Priority::default())
        } else {
            (UNWATCHED, Priority::Low)
        };
        let measuring = cx.spawn(async move |this, cx| {
            loop {
                let Ok((engine, history, query)) = this.update(cx, |this, _| {
                    (this.engine.clone(), this.history.clone(), this.query)
                }) else {
                    return;
                };
                let (report, glance) = cx
                    .background_executor()
                    .spawn_with_priority(priority, async move {
                        // The history is opened here so that the window does not freeze.
                        let engine = engine.get_or_init(|| Mutex::new(Engine::open(&history)));
                        let mut engine = engine.lock().unwrap();
                        if !watched {
                            // Nobody sees the processes of the app left open in the details.
                            engine.follow(None, None);
                        }
                        engine.tick();
                        let report = watched.then(|| engine.report(query)).flatten();
                        (report, engine.peek(GLANCE))
                    })
                    .await;
                let pause = if glance.is_some() { pace } else { FIRST };
                this.update(cx, |this, cx| {
                    this.show(report, cx);
                    if let Some(glance) = glance {
                        cx.emit(Rc::new(glance));
                    }
                })
                .ok();
                cx.background_executor().timer(pause).await;
            }
        });
        self.measuring = Some((watched, measuring));
    }

    /// Changes what is shown, without waiting for the next reading.
    pub fn ask(&mut self, query: Query, cx: &mut Context<Self>) {
        self.query = query;
        cx.notify();
        let engine = self.engine.clone();
        self.asking = cx.spawn(async move |this, cx| {
            let report = cx
                .background_spawn(async move { engine.get()?.lock().unwrap().report(query) })
                .await;
            this.update(cx, |this, cx| this.show(report, cx)).ok();
        });
    }

    pub fn show(&mut self, report: Option<Report>, cx: &mut Context<Self>) {
        // The answer to an old question is no longer needed.
        if let Some(report) = report.filter(|report| report.query == self.query) {
            self.report = Some(Rc::new(report));
            cx.notify();
        }
    }

    /// To be called before quitting: the last minute is still in memory.
    pub fn save(&self) {
        if let Some(engine) = self.engine.get() {
            engine.lock().unwrap().save();
        }
    }
}
