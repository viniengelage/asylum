//! Which docks the agent is using right now, so their tabs can show it, and which tabs the agent
//! put on screen itself, so they go away again once it is done with them.

use collections::HashMap;
use gpui::{AnyElement, App, EntityId, Global, IntoElement as _, SharedString, Window};
use i18n::t;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

/// How long a tab the agent opened stays after it finishes with the dock.
pub const AGENT_DOCK_LINGER: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentDockState {
    Using,
    WaitingForYou,
}

pub type AgentDockCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// What one agent thread is doing with a dock, and how the dock reaches the thread.
#[derive(Clone)]
pub struct AgentDockUse {
    pub state: AgentDockState,
    /// The running tool's label, e.g. "Consultou cobrancas".
    pub detail: SharedString,
    pub stop: AgentDockCallback,
    pub show_thread: AgentDockCallback,
}

#[derive(Clone, Default)]
struct DockUse {
    /// What each agent thread is doing with the dock.
    by_thread: HashMap<EntityId, AgentDockUse>,
    finished_at: Option<Instant>,
    /// The dock wasn't on screen when the agent reached for it.
    shown_by_agent: bool,
    user_opened: bool,
}

impl DockUse {
    /// The use the dock shows: a thread waiting for the user wins over one working.
    fn current(&self) -> Option<&AgentDockUse> {
        self.by_thread
            .values()
            .find(|dock_use| dock_use.state == AgentDockState::WaitingForYou)
            .or_else(|| self.by_thread.values().next())
    }

    fn state(&self) -> Option<AgentDockState> {
        self.current().map(|dock_use| dock_use.state)
    }
}

/// Docks by their panel's persistent name.
#[derive(Default)]
pub struct AgentDockActivity {
    docks: HashMap<&'static str, DockUse>,
}

impl Global for AgentDockActivity {}

/// Whether a tab the agent put on screen should go now: it wasn't there before the agent, the
/// user never opened it, and the agent finished with it a while ago.
pub(crate) fn tab_expired(
    shown_by_agent: bool,
    user_opened: bool,
    finished_at: Option<Instant>,
    now: Instant,
) -> bool {
    shown_by_agent
        && !user_opened
        && finished_at
            .is_some_and(|finished_at| now.duration_since(finished_at) >= AGENT_DOCK_LINGER)
}

pub fn agent_dock_state(panel_name: &str, cx: &App) -> Option<AgentDockState> {
    cx.try_global::<AgentDockActivity>()?
        .docks
        .get(panel_name)?
        .state()
}

pub fn agent_dock_use(panel_name: &str, cx: &App) -> Option<AgentDockUse> {
    cx.try_global::<AgentDockActivity>()?
        .docks
        .get(panel_name)?
        .current()
        .cloned()
}

/// The violet banner at the top of a dock the agent is using, saying what it does, with Parar
/// and Ver na thread. `None` while the agent isn't using the dock.
pub fn agent_dock_banner(
    panel_name: &str,
    dock_name: SharedString,
    cx: &App,
) -> Option<AnyElement> {
    let dock_use = agent_dock_use(panel_name, cx)?;
    let title = match dock_use.state {
        AgentDockState::Using => t!("workspace.agent_dock.using", dock = dock_name),
        AgentDockState::WaitingForYou => t!("workspace.agent_dock.waiting", dock = dock_name),
    };
    let stop = dock_use.stop.clone();
    let show_thread = dock_use.show_thread.clone();
    Some(
        ui::AgentActivityBanner::new(SharedString::from(format!(
            "agent-dock-banner-{panel_name}"
        )))
        .title(title)
        .detail(dock_use.detail)
        .waiting(dock_use.state == AgentDockState::WaitingForYou)
        .stop_label(t!("workspace.agent_dock.stop"))
        .show_thread_label(t!("workspace.agent_dock.show_thread"))
        .on_stop(move |window, cx| stop(window, cx))
        .on_show_thread(move |window, cx| show_thread(window, cx))
        .into_any_element(),
    )
}

/// Called when the agent shows a dock. `was_shown` says whether it was on screen already, in
/// which case it stays when the agent is done.
pub fn note_agent_showed_dock(panel_name: &'static str, was_shown: bool, cx: &mut App) {
    let dock = cx
        .default_global::<AgentDockActivity>()
        .docks
        .entry(panel_name)
        .or_default();
    if !was_shown && !dock.user_opened {
        dock.shown_by_agent = true;
    }
}

pub fn note_user_opened_dock(panel_name: &str, cx: &mut App) {
    if let Some(dock) = cx
        .try_global::<AgentDockActivity>()
        .and_then(|activity| activity.docks.get(panel_name))
        && (dock.user_opened || !dock.shown_by_agent)
    {
        return;
    }
    if let Some(dock) = cx
        .default_global::<AgentDockActivity>()
        .docks
        .get_mut(panel_name)
    {
        dock.user_opened = true;
    }
}

/// Replaces what one agent thread is doing with docks. Returns whether a dock was left by every
/// thread, so the caller knows to come back after [`AGENT_DOCK_LINGER`].
pub fn set_thread_dock_states(
    thread: EntityId,
    states: &HashMap<&'static str, AgentDockUse>,
    now: Instant,
    cx: &mut App,
) -> bool {
    // The thread calls this on every change, streamed text included; touching the global only
    // when something changed keeps the tabs from redrawing for nothing.
    let unchanged = |activity: &AgentDockActivity| {
        let same = |known: Option<&AgentDockUse>, new: Option<&AgentDockUse>| match (known, new) {
            (None, None) => true,
            (Some(known), Some(new)) => known.state == new.state && known.detail == new.detail,
            _ => false,
        };
        activity
            .docks
            .iter()
            .all(|(panel_name, dock)| same(dock.by_thread.get(&thread), states.get(panel_name)))
            && states
                .keys()
                .all(|panel_name| activity.docks.contains_key(panel_name))
    };
    match cx.try_global::<AgentDockActivity>() {
        Some(activity) if unchanged(activity) => return false,
        None if states.is_empty() => return false,
        _ => {}
    }
    let activity = cx.default_global::<AgentDockActivity>();
    let mut some_finished = false;
    for (panel_name, dock) in activity.docks.iter_mut() {
        let was_used = dock.state().is_some();
        match states.get(panel_name) {
            Some(dock_use) => {
                dock.by_thread.insert(thread, dock_use.clone());
            }
            None => {
                dock.by_thread.remove(&thread);
            }
        }
        if dock.state().is_some() {
            dock.finished_at = None;
        } else if was_used {
            dock.finished_at = Some(now);
            some_finished = true;
        }
    }
    for (panel_name, dock_use) in states {
        if !activity.docks.contains_key(panel_name) {
            let mut dock = DockUse::default();
            dock.by_thread.insert(thread, dock_use.clone());
            activity.docks.insert(panel_name, dock);
        }
    }
    some_finished
}

/// The docks whose tab should go now, forgotten as they are returned. Docks nobody uses that
/// stay on screen are forgotten too.
pub fn take_expired_docks(now: Instant, cx: &mut App) -> Vec<&'static str> {
    let Some(activity) = cx.try_global::<AgentDockActivity>() else {
        return Vec::new();
    };
    if activity.docks.is_empty() {
        return Vec::new();
    }
    let activity = cx.default_global::<AgentDockActivity>();
    let mut expired = Vec::new();
    activity.docks.retain(|panel_name, dock| {
        if dock.state().is_some() {
            return true;
        }
        if tab_expired(dock.shown_by_agent, dock.user_opened, dock.finished_at, now) {
            expired.push(*panel_name);
            return false;
        }
        dock.shown_by_agent && !dock.user_opened
    });
    expired
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dock_use(state: AgentDockState) -> AgentDockUse {
        AgentDockUse {
            state,
            detail: "Consultou cobrancas".into(),
            stop: Rc::new(|_, _| {}),
            show_thread: Rc::new(|_, _| {}),
        }
    }

    #[test]
    fn a_tab_the_agent_opened_goes_30_seconds_after_it_finishes() {
        let finished = Instant::now();
        let later = |seconds| finished + Duration::from_secs(seconds);
        assert!(!tab_expired(true, false, None, later(60)));
        assert!(!tab_expired(true, false, Some(finished), later(29)));
        assert!(tab_expired(true, false, Some(finished), later(30)));
        assert!(!tab_expired(true, true, Some(finished), later(60)));
        assert!(!tab_expired(false, false, Some(finished), later(60)));
    }

    #[gpui::test]
    fn tracks_docks_across_threads(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let first = EntityId::from(1_u64);
            let second = EntityId::from(2_u64);
            let start = Instant::now();
            let using = HashMap::from_iter([("DatabasePanel", dock_use(AgentDockState::Using))]);
            let waiting =
                HashMap::from_iter([("DatabasePanel", dock_use(AgentDockState::WaitingForYou))]);

            assert!(!set_thread_dock_states(first, &using, start, cx));
            note_agent_showed_dock("DatabasePanel", false, cx);
            assert!(!set_thread_dock_states(second, &waiting, start, cx));
            assert_eq!(
                agent_dock_state("DatabasePanel", cx),
                Some(AgentDockState::WaitingForYou)
            );

            assert!(!set_thread_dock_states(
                second,
                &HashMap::default(),
                start,
                cx
            ));
            assert_eq!(
                agent_dock_state("DatabasePanel", cx),
                Some(AgentDockState::Using)
            );
            assert!(set_thread_dock_states(
                first,
                &HashMap::default(),
                start,
                cx
            ));
            assert_eq!(agent_dock_state("DatabasePanel", cx), None);

            assert!(take_expired_docks(start + Duration::from_secs(10), cx).is_empty());
            assert_eq!(
                take_expired_docks(start + AGENT_DOCK_LINGER, cx),
                ["DatabasePanel"]
            );
            assert!(take_expired_docks(start + AGENT_DOCK_LINGER, cx).is_empty());
        });
    }

    #[gpui::test]
    fn keeps_a_tab_the_user_opened(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let thread = EntityId::from(1_u64);
            let start = Instant::now();
            let using = HashMap::from_iter([("ApiPanel", dock_use(AgentDockState::Using))]);
            set_thread_dock_states(thread, &using, start, cx);
            note_agent_showed_dock("ApiPanel", false, cx);
            note_user_opened_dock("ApiPanel", cx);
            set_thread_dock_states(thread, &HashMap::default(), start, cx);
            assert!(take_expired_docks(start + AGENT_DOCK_LINGER, cx).is_empty());
        });
    }
}
