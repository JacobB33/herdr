//! Live agent previews owned by the client, using existing endpoint focus methods.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SidebarTarget {
    pub(super) workspace: WorkspaceNavigationTarget,
    pub(super) pane_id: String,
}

impl SidebarTarget {
    pub(super) fn matches(&self, endpoint: &ClientEndpointId, pane: &str) -> bool {
        &self.workspace.endpoint_id == endpoint && self.pane_id == pane
    }
}

#[derive(Clone)]
pub(super) struct SidebarNavigation {
    pub(super) selected: SidebarTarget,
    original: Option<SidebarTarget>,
}

impl ClientShellState {
    fn sidebar_target(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
    ) -> Option<SidebarTarget> {
        let snapshot = self
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)?
            .snapshot
            .as_deref()?;
        let pane = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id)?;
        Some(SidebarTarget {
            workspace: self.navigation_target(endpoint_id, &pane.workspace_id)?,
            pane_id: pane_id.to_owned(),
        })
    }

    fn sidebar_target_valid(&self, target: &SidebarTarget) -> bool {
        self.navigation_target_valid(&target.workspace)
            && self
                .endpoints
                .iter()
                .find(|endpoint| endpoint.endpoint_id == target.workspace.endpoint_id)
                .and_then(|endpoint| endpoint.snapshot.as_deref())
                .is_some_and(|snapshot| {
                    snapshot.panes.iter().any(|pane| {
                        pane.pane_id == target.pane_id
                            && pane.workspace_id == target.workspace.workspace_id
                    })
                })
    }

    fn sidebar_agent_targets(&self) -> Vec<SidebarTarget> {
        super::unified_sidebar::tree_rows(
            &self.endpoints,
            &self.active_endpoint_id,
            &self.collapsed_endpoints,
            &self.collapsed_groups,
            &self.remote_collapsed_groups,
            &self.collapsed_agent_workspaces,
            self.config.agent_panel_sort,
        )
        .into_iter()
        .filter_map(|row| match row.kind {
            super::unified_sidebar::TreeRowKind::Agent(agent)
                if row.endpoint.status == ClientEndpointStatus::Online =>
            {
                self.sidebar_target(&row.endpoint.endpoint_id, &agent.pane_id)
            }
            _ => None,
        })
        .collect()
    }

    pub(super) fn enter_sidebar_navigation(&mut self, outcome: &mut ClientShellInput) {
        if !self.config.sidebar_unified_tree
            || self.sidebar_collapsed
            || self.mobile_layout_active()
        {
            return;
        }
        let targets = self.sidebar_agent_targets();
        let original = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.focused_pane_id.as_deref())
            .and_then(|pane_id| self.sidebar_target(&self.active_endpoint_id, pane_id));
        let selected = original
            .as_ref()
            .and_then(|original| targets.iter().find(|target| *target == original))
            .or_else(|| targets.first())
            .cloned();
        let Some(selected) = selected else { return };
        self.sidebar_navigation = Some(SidebarNavigation { selected, original });
        self.mode = ClientShellMode::SidebarNav;
        self.reveal_sidebar_agent = true;
        self.preview_sidebar_agent(outcome);
        outcome.repaint = true;
    }

    pub(super) fn reconcile_sidebar_navigation(&mut self) {
        let valid = self.config.sidebar_unified_tree
            && !self.sidebar_collapsed
            && !self.mobile_layout_active()
            && self.sidebar_navigation.as_ref().is_some_and(|nav| {
                self.sidebar_target_valid(&nav.selected)
                    && self.sidebar_agent_targets().contains(&nav.selected)
            });
        if self.mode != ClientShellMode::SidebarNav || !valid {
            self.sidebar_navigation = None;
            if self.mode == ClientShellMode::SidebarNav {
                self.mode = ClientShellMode::Terminal;
            }
        }
    }

    fn preview_sidebar_agent(&mut self, outcome: &mut ClientShellInput) {
        let Some(target) = self
            .sidebar_navigation
            .as_ref()
            .map(|nav| nav.selected.clone())
        else {
            return;
        };
        if self.sidebar_target_valid(&target) {
            self.focus_or_activate(
                target.workspace.endpoint_id,
                ClientEndpointFocusTarget::Pane(target.pane_id),
                outcome,
            );
        }
    }

    pub(super) fn route_sidebar_navigation_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) {
        self.reconcile_sidebar_navigation();
        let Some(nav) = self.sidebar_navigation.as_ref() else {
            outcome.repaint = true;
            return;
        };
        let selected = nav.selected.clone();
        if key.code == KeyCode::Esc || self.config.keybinds.matches_prefix(key) {
            let original = self.sidebar_navigation.take().and_then(|nav| nav.original);
            self.mode = ClientShellMode::Terminal;
            if let Some(original) = original.filter(|target| self.sidebar_target_valid(target)) {
                self.focus_or_activate(
                    original.workspace.endpoint_id,
                    ClientEndpointFocusTarget::Pane(original.pane_id),
                    outcome,
                );
            }
            outcome.repaint = true;
            return;
        }
        let targets = self.sidebar_agent_targets();
        if !targets.contains(&selected) {
            self.sidebar_navigation = None;
            self.mode = ClientShellMode::Terminal;
            outcome.repaint = true;
            return;
        }
        let plain = key.modifiers.is_empty();
        let control = key.modifiers == crossterm::event::KeyModifiers::CONTROL;
        if (plain && key.code == KeyCode::Enter) || (control && key.code == KeyCode::Char('l')) {
            self.preview_sidebar_agent(outcome);
            self.sidebar_navigation = None;
            self.mode = ClientShellMode::Terminal;
            outcome.repaint = true;
            return;
        }
        let delta = match key.code {
            KeyCode::Char('j') if plain || control => 1,
            KeyCode::Down if plain => 1,
            KeyCode::Char('k') if plain || control => -1,
            KeyCode::Up if plain => -1,
            _ => return,
        };
        let Some(index) = targets.iter().position(|target| target == &selected) else {
            self.sidebar_navigation = None;
            self.mode = ClientShellMode::Terminal;
            outcome.repaint = true;
            return;
        };
        let next = if delta > 0 {
            index.saturating_add(1).min(targets.len().saturating_sub(1))
        } else {
            index.saturating_sub(1)
        };
        if let Some(target) = targets.get(next).filter(|_| next != index) {
            if let Some(nav) = &mut self.sidebar_navigation {
                nav.selected = target.clone();
            }
            self.reveal_sidebar_agent = true;
            self.preview_sidebar_agent(outcome);
            outcome.repaint = true;
        }
    }
}
