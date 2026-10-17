//! Client-owned workspace/agent tree. Row ordering also drives keyboard navigation.
use super::render::{put_text, ShellRenderState};
use super::*;

pub(super) enum TreeRowKind<'a> {
    Machine,
    Workspace(WorkspaceEntry),
    Agent(&'a crate::protocol::ClientShellAgent),
}

pub(super) struct TreeRow<'a> {
    pub(super) endpoint: &'a ClientShellEndpoint,
    pub(super) kind: TreeRowKind<'a>,
}

pub(super) fn tree_rows<'a>(
    endpoints: &'a [ClientShellEndpoint],
    active: &ClientEndpointId,
    collapsed_endpoints: &HashSet<ClientEndpointId>,
    collapsed_groups: &HashSet<String>,
    remote_groups: &HashMap<ClientEndpointId, HashSet<String>>,
    collapsed_agents: &HashSet<(ClientEndpointId, String)>,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<TreeRow<'a>> {
    // Group once; do not rescan every agent for each workspace.
    let mut groups: HashMap<(usize, &str), Vec<&crate::protocol::ClientShellAgent>> =
        HashMap::new();
    for row in super::aggregate_navigation::aggregate_agent_rows(endpoints, active, sort) {
        groups
            .entry((row.endpoint.endpoint_index, &row.agent.workspace_id))
            .or_default()
            .push(row.agent);
    }
    let empty = HashSet::new();
    let mut rows = Vec::new();
    for (index, endpoint) in endpoints.iter().enumerate() {
        if endpoints.len() > 1 {
            rows.push(TreeRow {
                endpoint,
                kind: TreeRowKind::Machine,
            });
        }
        if collapsed_endpoints.contains(&endpoint.endpoint_id) {
            continue;
        }
        let Some(snapshot) = endpoint.snapshot.as_deref() else {
            continue;
        };
        let collapsed = if endpoint.endpoint_id.is_local() {
            collapsed_groups
        } else {
            remote_groups.get(&endpoint.endpoint_id).unwrap_or(&empty)
        };
        for entry in render::workspace_entries(snapshot, collapsed) {
            let workspace = &snapshot.workspaces[entry.index];
            rows.push(TreeRow {
                endpoint,
                kind: TreeRowKind::Workspace(entry),
            });
            if collapsed_agents
                .contains(&(endpoint.endpoint_id.clone(), workspace.workspace_id.clone()))
            {
                continue;
            }
            if let Some(agents) = groups.remove(&(index, workspace.workspace_id.as_str())) {
                rows.extend(agents.into_iter().map(|agent| TreeRow {
                    endpoint,
                    kind: TreeRowKind::Agent(agent),
                }));
            }
        }
    }
    rows
}

pub(super) fn render_tree(
    buffer: &mut Buffer,
    area: Rect,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    render::render_sidebar_background(buffer, area, palette);
    if area.width <= 1 || area.height < 3 {
        return;
    }
    hits.sidebar_divider = Rect::new(area.right() - 1, area.y, 1, area.height);
    let content = Rect::new(area.x, area.y, area.width - 1, area.height);
    put_text(
        buffer,
        content.x,
        content.y,
        content.width,
        " spaces + agents",
        Style::default()
            .fg(palette.overlay0)
            .add_modifier(Modifier::BOLD),
    );
    let body = Rect::new(content.x, content.y + 1, content.width, content.height - 2);
    hits.workspace_body = body;
    let rows = tree_rows(
        state.endpoints,
        state.active_endpoint_id,
        state.collapsed_endpoints,
        state.collapsed_groups,
        state.remote_collapsed_groups,
        state.collapsed_agent_workspaces,
        config.agent_panel_sort,
    );
    let empty = HashSet::new();
    let mut workspace_tokens = Vec::with_capacity(rows.len());
    let mut agent_tokens = Vec::with_capacity(rows.len());
    let mut heights = Vec::with_capacity(rows.len());
    for row in &rows {
        let tokens = match row.kind {
            TreeRowKind::Workspace(entry) => row.endpoint.snapshot.as_deref().map(|snapshot| {
                let collapsed = if row.endpoint.endpoint_id.is_local() {
                    state.collapsed_groups
                } else {
                    state
                        .remote_collapsed_groups
                        .get(&row.endpoint.endpoint_id)
                        .unwrap_or(&empty)
                };
                let workspace = &snapshot.workspaces[entry.index];
                let status =
                    super::sidebar::displayed_workspace_status(snapshot, workspace, collapsed);
                super::sidebar::workspace_rows(workspace, status, entry.indented, &config.spaces)
            }),
            _ => None,
        };
        let prepared_agent = match row.kind {
            TreeRowKind::Agent(agent) => row.endpoint.snapshot.as_deref().and_then(|snapshot| {
                super::agent_sidebar::agent_row(snapshot, &agent.pane_id, config, None)
            }),
            _ => None,
        };
        let height = tokens
            .as_ref()
            .map(|tokens| tokens.len())
            .or_else(|| prepared_agent.as_ref().map(|agent| agent.rows.len()))
            .unwrap_or(1);
        heights.push(height.max(1).min(usize::from(body.height)) as u16);
        agent_tokens.push(prepared_agent);
        workspace_tokens.push(tokens);
    }
    let gaps = vec![0; rows.len()];
    let reveal = std::mem::take(state.reveal_sidebar_agent);
    let reveal_navigation = std::mem::take(state.reveal_navigation_workspace);
    let reveal_focused = std::mem::take(state.reveal_focused_workspace);
    let reveal_workspace = reveal_navigation || reveal_focused;
    let agent_target = (reveal || reveal_focused)
        .then(|| {
            rows.iter().position(|row| {
        matches!(row.kind, TreeRowKind::Agent(agent) if state.sidebar_navigation.is_some_and(|nav| {
            nav.selected.matches(&row.endpoint.endpoint_id, &agent.pane_id)
        }))
    })
        })
        .flatten();
    let target = agent_target.or_else(|| {
        reveal_workspace
            .then(|| {
                rows.iter().position(|row| match row.kind {
                    TreeRowKind::Workspace(entry) => {
                        row.endpoint.snapshot.as_deref().is_some_and(|snapshot| {
                            let workspace = &snapshot.workspaces[entry.index];
                            state.selected_workspace_id.map_or(
                                &row.endpoint.endpoint_id == state.active_endpoint_id
                                    && workspace.focused,
                                |target| {
                                    target
                                        .matches(&row.endpoint.endpoint_id, &workspace.workspace_id)
                                },
                            )
                        })
                    }
                    _ => false,
                })
            })
            .flatten()
    });
    if let Some(target) = target {
        *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal(
            &heights,
            &gaps,
            body.height,
            *state.workspace_scroll,
            target,
        );
    }
    let metrics =
        super::scroll::list_scroll_metrics(&heights, &gaps, body.height, *state.workspace_scroll);
    hits.workspace_max_scroll = metrics.max_offset_from_bottom;
    hits.workspace_scroll_metrics = Some(metrics);
    *state.workspace_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for (index, row) in rows.iter().enumerate().skip(*state.workspace_scroll) {
        if y.saturating_add(heights[index]) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, width, heights[index]);
        match row.kind {
            TreeRowKind::Machine => {
                let collapsed = state
                    .collapsed_endpoints
                    .contains(&row.endpoint.endpoint_id);
                let status_badge = super::endpoint_sidebar::render_endpoint_row(
                    buffer,
                    rect,
                    if collapsed { "▸" } else { "▾" },
                    row.endpoint,
                    collapsed && &row.endpoint.endpoint_id == state.active_endpoint_id,
                    state.machine_diagnostics,
                    palette,
                );
                hits.machines.push(MachineHit {
                    rect,
                    status_badge,
                    collapse_toggle: Rect::new(rect.x + 1, rect.y, u16::from(rect.width > 1), 1),
                    endpoint_id: row.endpoint.endpoint_id.clone(),
                });
            }
            TreeRowKind::Workspace(entry) => {
                let Some(snapshot) = row.endpoint.snapshot.as_deref() else {
                    continue;
                };
                let workspace = &snapshot.workspaces[entry.index];
                let collapsed = if row.endpoint.endpoint_id.is_local() {
                    state.collapsed_groups
                } else {
                    state
                        .remote_collapsed_groups
                        .get(&row.endpoint.endpoint_id)
                        .unwrap_or(&empty)
                };
                let status =
                    super::sidebar::displayed_workspace_status(snapshot, workspace, collapsed);
                let selected = state.selected_workspace_id.is_some_and(|target| {
                    target.matches(&row.endpoint.endpoint_id, &workspace.workspace_id)
                });
                super::sidebar::render_workspace_rows(
                    buffer,
                    rect,
                    status,
                    config.status_indicators,
                    &entry,
                    workspace_tokens[index].take().unwrap_or_default(),
                    workspace.focused && &row.endpoint.endpoint_id == state.active_endpoint_id,
                    selected,
                    state.selected_workspace_id.is_some(),
                    state.dragged_workspace_id == Some(workspace.workspace_id.as_str())
                        && &row.endpoint.endpoint_id == state.active_endpoint_id,
                    palette,
                );
                let group_toggle = super::sidebar::render_parent_group_toggle(
                    buffer,
                    rect,
                    snapshot,
                    entry.index,
                    collapsed,
                    palette,
                );
                // The leading chevron folds this workspace's agents; the trailing
                // chevron retains the existing linked-worktree group behavior.
                let toggle = Rect::new(rect.x, rect.y, u16::from(rect.width > 0), 1);
                let folded = state.collapsed_agent_workspaces.contains(&(
                    row.endpoint.endpoint_id.clone(),
                    workspace.workspace_id.clone(),
                ));
                put_text(
                    buffer,
                    toggle.x,
                    toggle.y,
                    toggle.width,
                    if folded { "▸" } else { "▾" },
                    Style::default().fg(palette.accent),
                );
                hits.unified_workspace_toggles.push((
                    toggle,
                    row.endpoint.endpoint_id.clone(),
                    workspace.workspace_id.clone(),
                ));
                hits.workspaces.push(WorkspaceHit {
                    rect,
                    endpoint_id: row.endpoint.endpoint_id.clone(),
                    workspace_id: workspace.workspace_id.clone(),
                    indented: entry.indented,
                    group_toggle,
                });
            }
            TreeRowKind::Agent(agent) => {
                let selected = state.sidebar_navigation.is_some_and(|nav| {
                    nav.selected
                        .matches(&row.endpoint.endpoint_id, &agent.pane_id)
                });
                let agent_rect = Rect::new(
                    rect.x.saturating_add(2),
                    rect.y,
                    rect.width.saturating_sub(2),
                    rect.height,
                );
                if let Some(mut agent_row) = agent_tokens[index].take() {
                    agent_row.focused &= &row.endpoint.endpoint_id == state.active_endpoint_id
                        && row.endpoint.status == ClientEndpointStatus::Online;
                    super::agent_sidebar::render_agent_row(buffer, agent_rect, &agent_row, config);
                }
                put_text(
                    buffer,
                    rect.x,
                    rect.y,
                    rect.width.min(2),
                    " ├",
                    Style::default().fg(palette.overlay0),
                );
                if selected {
                    buffer.set_style(rect, Style::default().bg(palette.selection_bg));
                    put_text(
                        buffer,
                        rect.x,
                        rect.y,
                        1,
                        "▌",
                        Style::default().fg(palette.accent).bg(palette.selection_bg),
                    );
                }
                if row.endpoint.status != ClientEndpointStatus::Online {
                    buffer.set_style(
                        rect,
                        Style::default()
                            .fg(palette.overlay0)
                            .add_modifier(Modifier::DIM),
                    );
                }
                hits.endpoint_agents.push((
                    rect,
                    row.endpoint.endpoint_id.clone(),
                    agent.pane_id.clone(),
                ));
            }
        }
        y += heights[index];
    }
    if show_scrollbar {
        let track = Rect::new(body.right() - 1, body.y, 1, body.height);
        hits.workspace_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
    }
    let footer = content.bottom() - 1;
    hits.new_workspace = Rect::new(content.x, footer, content.width.min(5), 1);
    put_text(
        buffer,
        content.x,
        footer,
        content.width,
        " new",
        Style::default().fg(palette.overlay0),
    );
    let attention = state
        .endpoints
        .iter()
        .filter_map(|endpoint| endpoint.snapshot.as_deref())
        .any(super::global_menu::global_menu_attention);
    let launcher_width = content.width.min(if attention { 8 } else { 6 });
    hits.global_launcher = Rect::new(content.right() - launcher_width, footer, launcher_width, 1);
    put_text(
        buffer,
        hits.global_launcher.x,
        footer,
        launcher_width,
        if attention { " ! herdr" } else { " herdr" },
        Style::default().fg(if attention {
            palette.accent
        } else {
            palette.overlay0
        }),
    );
    hits.sidebar_toggle = Rect::new(content.right() - 1, content.y, 1, 1);
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        content.y,
        1,
        "«",
        Style::default().fg(palette.overlay0),
    );
}
