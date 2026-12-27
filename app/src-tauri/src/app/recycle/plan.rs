//! Where the window's WebView stands. Every change goes through here, so the races between
//! locks, page loads, showing and quitting can be tested without a window.

use crate::harden::Processes;
use std::sync::Arc;

#[derive(Default)]
pub struct Plan {
    /// The processes of the WebView in the window, while there is one.
    live: Option<Arc<Processes>>,
    /// The processes of the WebView being shut down.
    dying: Option<Arc<Processes>>,
    generation: u64,
    building: bool,
    ending: bool,
    /// A lock arrived while a WebView was being built.
    renew_after_build: bool,
    show_when_loaded: bool,
    quitting: bool,
}

#[derive(Debug)]
pub enum Show {
    /// The WebView is there: bring the window forward.
    Now,
    /// One is on its way and shows the window once loaded.
    WhenLoaded,
    /// There is none: build one, which shows the window once loaded.
    Build,
}

pub struct Loaded {
    pub live: Option<Arc<Processes>>,
    pub show: bool,
    /// A lock came during the build: this WebView goes too.
    pub renew: bool,
}

impl Plan {
    pub fn starting(background: bool) -> Plan {
        Plan {
            show_when_loaded: !background,
            ..Plan::default()
        }
    }

    pub fn live(&self) -> Option<Arc<Processes>> {
        self.live.clone()
    }

    pub fn quitting(&self) -> bool {
        self.quitting
    }

    /// A WebView that fails belongs to this generation, not to one already replaced.
    pub fn is_current(&self, generation: u64) -> bool {
        self.generation == generation && !self.quitting
    }

    /// A lock asks for a fresh WebView. The processes to end, when it is this call's job.
    pub fn renew(&mut self) -> Option<Arc<Processes>> {
        if self.quitting || self.ending {
            return None;
        }
        if self.building {
            self.renew_after_build = true;
            return None;
        }
        let old = self.live.take()?;
        self.ending = true;
        self.dying = Some(old.clone());
        Some(old)
    }

    /// The work that ends the old WebView could not start: it stays.
    pub fn renew_failed(&mut self) {
        self.ending = false;
        self.live = self.dying.take();
    }

    /// The old WebView's processes are gone. True when a new one should be built now:
    /// the window was on screen, or someone asked to see it meanwhile.
    pub fn ended(&mut self, was_visible: bool) -> bool {
        self.dying = None;
        self.ending = false;
        !self.quitting && (was_visible || self.show_when_loaded)
    }

    /// Starts building a WebView with `processes`. Its generation, or None when no build
    /// is wanted now.
    pub fn begin_build(&mut self, processes: Arc<Processes>) -> Option<u64> {
        if self.building || self.ending || self.quitting || self.live.is_some() {
            return None;
        }
        self.building = true;
        self.generation += 1;
        self.live = Some(processes);
        Some(self.generation)
    }

    pub fn build_failed(&mut self) {
        self.building = false;
        self.live = None;
    }

    /// The page of `generation` loaded. None for a page that no longer counts.
    pub fn loaded(&mut self, generation: u64) -> Option<Loaded> {
        if self.generation != generation || !self.building || self.quitting {
            return None;
        }
        self.building = false;
        Some(Loaded {
            live: self.live.clone(),
            show: std::mem::take(&mut self.show_when_loaded),
            renew: std::mem::take(&mut self.renew_after_build),
        })
    }

    /// Someone wants to see the window. None while quitting.
    pub fn show(&mut self) -> Option<Show> {
        if self.quitting {
            return None;
        }
        if self.building || self.ending {
            self.show_when_loaded = true;
            return Some(Show::WhenLoaded);
        }
        if self.live.is_none() {
            self.show_when_loaded = true;
            return Some(Show::Build);
        }
        Some(Show::Now)
    }

    /// From now on nothing is renewed or built.
    pub fn stop(&mut self) {
        self.quitting = true;
    }

    /// Stops, and hands over every process still to end.
    pub fn quit(&mut self) -> Vec<Arc<Processes>> {
        self.quitting = true;
        [self.live.take(), self.dying.take()]
            .into_iter()
            .flatten()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Arc<Processes> {
        Arc::new(Processes::default())
    }

    /// Starts and loads the first WebView.
    fn running(background: bool) -> (Plan, Loaded) {
        let mut plan = Plan::starting(background);
        let generation = plan.begin_build(fresh()).unwrap();
        let loaded = plan.loaded(generation).unwrap();
        (plan, loaded)
    }

    #[test]
    fn the_first_page_shows_the_window_unless_started_in_the_background() {
        assert!(running(false).1.show);
        let (_, loaded) = running(true);
        assert!(!loaded.show && !loaded.renew);
        assert!(loaded.live.is_some());
    }

    #[test]
    fn a_lock_ends_the_webview_once_and_builds_one_when_visible() {
        let (mut plan, _) = running(false);
        let old = plan.renew().expect("ends the live WebView");
        assert!(plan.live().is_none());
        assert!(plan.renew().is_none(), "a second lock joins the first");
        assert!(
            plan.begin_build(fresh()).is_none(),
            "no build while the old one ends"
        );
        assert!(matches!(plan.show(), Some(Show::WhenLoaded)));
        assert!(plan.ended(true));
        let generation = plan.begin_build(fresh()).unwrap();
        assert_eq!(generation, 2);
        assert!(plan.begin_build(fresh()).is_none(), "one build at a time");
        let loaded = plan.loaded(generation).unwrap();
        assert!(loaded.show, "asked for while ending");
        assert!(!Arc::ptr_eq(&old, &loaded.live.unwrap()));
    }

    #[test]
    fn a_hidden_window_gets_no_webview_until_shown() {
        let (mut plan, _) = running(true);
        plan.renew().unwrap();
        assert!(!plan.ended(false), "nothing to build while hidden");
        assert!(plan.live().is_none());
        assert!(matches!(plan.show(), Some(Show::Build)));
        let generation = plan.begin_build(fresh()).unwrap();
        assert!(plan.loaded(generation).unwrap().show);
    }

    #[test]
    fn a_lock_during_a_build_replaces_that_webview_too() {
        let mut plan = Plan::starting(false);
        let generation = plan.begin_build(fresh()).unwrap();
        assert!(plan.renew().is_none());
        let loaded = plan.loaded(generation).unwrap();
        assert!(loaded.renew);
        assert!(plan.renew().is_some(), "then it ends like any other");
    }

    #[test]
    fn old_pages_and_old_failures_do_not_count() {
        let (mut plan, _) = running(false);
        assert!(plan.is_current(1));
        plan.renew().unwrap();
        plan.ended(true);
        let generation = plan.begin_build(fresh()).unwrap();
        assert!(plan.loaded(1).is_none(), "a late load of the old page");
        assert!(!plan.is_current(1), "a late failure of the old WebView");
        assert!(plan.is_current(generation));
        assert!(plan.loaded(generation).is_some());
        assert!(plan.loaded(generation).is_none(), "a page loads once");
    }

    #[test]
    fn quitting_during_a_lock_ends_both_and_builds_nothing() {
        let (mut plan, _) = running(false);
        plan.renew().unwrap();
        let generation_before = plan.generation;
        assert!(plan.renew().is_none());
        let left = plan.quit();
        assert_eq!(left.len(), 1, "the dying WebView");
        assert!(!plan.ended(true), "no rebuild after quit");
        assert!(plan.begin_build(fresh()).is_none());
        assert!(plan.show().is_none());
        assert!(plan.renew().is_none());
        assert!(!plan.is_current(generation_before));
    }

    #[test]
    fn quitting_during_a_build_ignores_its_page() {
        let mut plan = Plan::starting(false);
        let generation = plan.begin_build(fresh()).unwrap();
        assert_eq!(plan.quit().len(), 1, "the WebView being built");
        assert!(plan.loaded(generation).is_none());
        assert!(plan.quit().is_empty(), "quitting twice is fine");
    }

    #[test]
    fn a_failed_build_or_renew_leaves_a_usable_plan() {
        let mut plan = Plan::starting(false);
        plan.begin_build(fresh()).unwrap();
        plan.build_failed();
        assert!(plan.live().is_none());
        assert!(
            matches!(plan.show(), Some(Show::Build)),
            "the next show tries again"
        );
        let generation = plan.begin_build(fresh()).unwrap();
        plan.loaded(generation).unwrap();
        plan.renew().unwrap();
        plan.renew_failed();
        assert!(
            plan.live().is_some(),
            "the old WebView is still the live one"
        );
        assert!(plan.renew().is_some(), "and the next lock ends it");
    }
}
