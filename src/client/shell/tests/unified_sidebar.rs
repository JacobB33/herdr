use super::*;

fn tree_config() -> ClientShellConfig {
    let config: Config =
        toml::from_str("[ui]\nsidebar_unified_tree = true\n[keys]\nsidebar_nav = 'prefix+a'\n")
            .expect("tree config");
    ClientShellConfig::from_config(&config)
}

fn populated(count: usize) -> ClientShellSnapshot {
    let mut projected = snapshot();
    let workspace = projected.workspaces[0].clone();
    let tab = projected.tabs[0].clone();
    let pane = projected.panes[0].clone();
    projected.workspaces.clear();
    projected.tabs.clear();
    projected.panes.clear();
    for number in 1..=count {
        let workspace_id = format!("ws_{number}");
        let tab_id = format!("tab_{number}");
        let pane_id = format!("pane_{number}");
        let mut workspace = workspace.clone();
        workspace.workspace_id = workspace_id.clone();
        workspace.active_tab_id = tab_id.clone();
        workspace.label = format!("workspace-{number}");
        workspace.number = number;
        workspace.focused = number == 1;
        projected.workspaces.push(workspace);
        let mut tab = tab.clone();
        tab.tab_id = tab_id.clone();
        tab.workspace_id = workspace_id.clone();
        tab.focused = number == 1;
        projected.tabs.push(tab);
        let mut pane = pane.clone();
        pane.pane_id = pane_id.clone();
        pane.workspace_id = workspace_id.clone();
        pane.tab_id = tab_id.clone();
        pane.focused = number == 1;
        projected.panes.push(pane);
        let mut agent = agent(
            &format!("agent-{number}"),
            crate::api::schema::AgentStatus::Idle,
            number as u64,
        );
        agent.pane_id = pane_id;
        agent.workspace_id = workspace_id;
        agent.tab_id = tab_id;
        agent.focused = number == 1;
        projected.agents.push(agent);
    }
    projected
}

fn tree_state(count: usize) -> ClientShellState {
    let mut state = ClientShellState::new(tree_config());
    state.set_snapshot(Box::new(populated(count)));
    state.set_pane_surface(surface());
    state.compose(110, 30).expect("tree frame");
    state
}

fn enter(state: &mut ClientShellState) -> ClientShellInput {
    state.handle_input_bytes(&[0x02]);
    let outcome = state.handle_input_bytes(b"a");
    assert_eq!(state.mode, ClientShellMode::SidebarNav);
    outcome
}

fn focused(outcome: &ClientShellInput, pane_id: &str) -> bool {
    outcome.actions.iter().any(|action| matches!(action,
        ClientShellAction::Endpoint { request, .. }
        if matches!(&request.method, crate::api::schema::Method::PaneFocus(target) if target.pane_id == pane_id)))
}

#[test]
fn unified_sidebar_nests_agents_and_preserves_workspace_hits() {
    let state = tree_state(3);
    assert!(state.hits.sidebar_section_divider.is_empty());
    assert_eq!(state.hits.endpoint_agents.len(), 3);
    for (index, workspace) in state.hits.workspaces.iter().enumerate() {
        let (agent, endpoint, pane) = &state.hits.endpoint_agents[index];
        assert_eq!(*endpoint, ClientEndpointId::Local);
        assert_eq!(pane, &format!("pane_{}", index + 1));
        assert_eq!(agent.y, workspace.rect.bottom());
        if let Some(next) = state.hits.workspaces.get(index + 1) {
            assert_eq!(next.rect.y, agent.bottom());
        }
    }
}

#[test]
fn unified_sidebar_navigation_previews_and_esc_restores_non_agent_origin() {
    let mut state = tree_state(2);
    let mut projected = populated(2);
    let mut shell = projected.panes[0].clone();
    shell.pane_id = "shell".into();
    projected.panes.push(shell);
    projected.focused_pane_id = Some("shell".into());
    state.set_snapshot(Box::new(projected));
    assert!(focused(&enter(&mut state), "pane_1"));
    assert!(focused(&state.handle_input_bytes(b"j"), "pane_2"));
    assert_eq!(
        state
            .snapshot
            .as_deref()
            .expect("snapshot")
            .focused_pane_id
            .as_deref(),
        Some("shell")
    );
    let outcome = state.handle_input_bytes(b"\x1b");
    assert!(focused(&outcome, "shell"));
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.sidebar_navigation.is_none());
}

#[test]
fn unified_sidebar_enter_and_control_l_keep_preview_and_consume_paste() {
    for commit in [b"\r".as_slice(), b"\x1b[108;5u".as_slice()] {
        let mut state = tree_state(2);
        enter(&mut state);
        state.handle_input_bytes(b"j");
        let paste = state.handle_raw_events(vec![RawInputEvent::Paste("do not type this".into())]);
        assert!(paste.requests.is_empty());
        assert!(paste.actions.is_empty());
        let outcome = state.handle_input_bytes(commit);
        assert!(focused(&outcome, "pane_2"));
        assert_eq!(state.mode, ClientShellMode::Terminal);
        assert!(state.sidebar_navigation.is_none());
    }
}

#[test]
fn unified_sidebar_agent_removal_and_reboot_do_not_retarget_cursor() {
    for reboot in [false, true] {
        let mut state = tree_state(2);
        enter(&mut state);
        state.handle_input_bytes(b"j");
        let mut next = populated(2);
        if reboot {
            next.boot_id = "new-boot".into();
        } else {
            next.panes.retain(|pane| pane.pane_id != "pane_2");
            next.agents.retain(|agent| agent.pane_id != "pane_2");
        }
        state.set_snapshot(Box::new(next));
        let mut outcome = ClientShellInput::default();
        state.route_sidebar_navigation_key(
            &crate::input::TerminalKey::new(KeyCode::Enter, KeyModifiers::empty()),
            &mut outcome,
        );
        assert!(!focused(&outcome, "pane_2"));
        assert!(state.sidebar_navigation.is_none());
    }
}

#[test]
fn unified_sidebar_folding_and_mouse_selection_exit_navigation() {
    let mut state = tree_state(2);
    enter(&mut state);
    state.compose(110, 30).expect("navigation frame");
    let toggle = state.hits.unified_workspace_toggles[0].0;
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: toggle.x,
        row: toggle.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert_eq!(state.mode, ClientShellMode::Terminal);
    state.compose(110, 30).expect("folded frame");
    assert_eq!(state.hits.endpoint_agents.len(), 1);
    assert_eq!(state.hits.endpoint_agents[0].2, "pane_2");
    assert_eq!(state.hits.workspaces.len(), 2);
}

#[test]
fn unified_sidebar_cross_machine_preview_preserves_cursor_and_restores_origin() {
    let mut state = tree_state(1);
    let profile = remote_profile();
    let remote = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&remote, ClientEndpointStatus::Online);
    let mut projected = populated(1);
    projected.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote, Box::new(projected));
    enter(&mut state);
    let next = state.handle_input_bytes(b"j");
    assert!(next.actions.iter().any(|action| matches!(action, ClientShellAction::ActivateEndpoint { endpoint_id, target: Some(ClientEndpointFocusTarget::Pane(pane)) } if endpoint_id == &remote && pane == "pane_1")));
    assert!(state.activate_endpoint_projection(&remote));
    assert_eq!(state.mode, ClientShellMode::SidebarNav);
    assert_eq!(
        state
            .sidebar_navigation
            .as_ref()
            .expect("cursor")
            .selected
            .workspace
            .endpoint_id,
        remote
    );
    let back = state.handle_input_bytes(b"\x1b");
    assert!(back.actions.iter().any(|action| matches!(action, ClientShellAction::ActivateEndpoint { endpoint_id: ClientEndpointId::Local, target: Some(ClientEndpointFocusTarget::Pane(pane)) } if pane == "pane_1")));
}

#[test]
fn unified_sidebar_cursor_is_revealed_after_focus_snapshot_and_resize() {
    let mut state = tree_state(15);
    enter(&mut state);
    for _ in 1..15 {
        state.handle_input_bytes(b"j");
    }
    let mut projected = populated(15);
    projected.revision = 2;
    projected.focused_workspace_id = Some("ws_15".into());
    projected.focused_tab_id = Some("tab_15".into());
    projected.focused_pane_id = Some("pane_15".into());
    for workspace in &mut projected.workspaces {
        workspace.focused = workspace.workspace_id == "ws_15";
    }
    state.set_snapshot(Box::new(projected));
    let mut preview_surface = surface();
    preview_surface.projection_revision = 2;
    preview_surface.panes[0].pane_id = "pane_15".into();
    state.set_pane_surface(preview_surface);
    state.compose(110, 30).expect("preview frame");
    assert!(state
        .hits
        .endpoint_agents
        .iter()
        .any(|(_, _, pane)| pane == "pane_15"));
    state.compose(110, 8).expect("small frame");
    assert!(state
        .hits
        .endpoint_agents
        .iter()
        .any(|(_, _, pane)| pane == "pane_15"));
    assert!(state
        .hits
        .endpoint_agents
        .iter()
        .all(|(rect, _, _)| rect.bottom() <= state.hits.workspace_body.bottom()));
}

#[test]
fn unified_sidebar_preserves_configured_agent_rows_and_dims_stale_machines() {
    let mut state = tree_state(1);
    assert_eq!(state.hits.endpoint_agents[0].0.height, 2);
    let profile = remote_profile();
    let remote = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&remote, ClientEndpointStatus::Online);
    let mut projected = populated(1);
    projected.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote, Box::new(projected));
    state.set_endpoint_status(&remote, ClientEndpointStatus::Reconnecting);
    let frame = state
        .compose(110, 30)
        .expect("cached tree")
        .to_ratatui_buffer()
        .expect("buffer");
    let (rect, _, _) = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, endpoint, _)| endpoint == &remote)
        .expect("cached agent");
    assert!(frame[(rect.x, rect.y)].modifier.contains(Modifier::DIM));
    enter(&mut state);
    state.handle_input_bytes(b"j");
    assert_eq!(
        state
            .sidebar_navigation
            .as_ref()
            .expect("cursor")
            .selected
            .workspace
            .endpoint_id,
        ClientEndpointId::Local
    );
}

#[test]
fn unified_sidebar_agent_exit_keeps_pane_but_invalidates_selection() {
    let mut state = tree_state(2);
    enter(&mut state);
    state.handle_input_bytes(b"j");
    let mut projected = populated(2);
    projected.agents.retain(|agent| agent.pane_id != "pane_2");
    state.set_snapshot(Box::new(projected));
    let outcome = state.handle_input_bytes(b"\r");
    assert!(!focused(&outcome, "pane_2"));
    assert_eq!(state.mode, ClientShellMode::Terminal);
}

#[test]
fn unified_sidebar_modified_keys_and_releases_never_reach_panes() {
    let mut state = tree_state(2);
    enter(&mut state);
    let before = state
        .sidebar_navigation
        .as_ref()
        .expect("cursor")
        .selected
        .clone();
    let ignored = state.handle_raw_events(vec![RawInputEvent::Key(
        crate::input::TerminalKey::new(KeyCode::Char('j'), KeyModifiers::ALT),
    )]);
    assert!(ignored.requests.is_empty());
    assert!(ignored.actions.is_empty());
    assert_eq!(
        state.sidebar_navigation.as_ref().expect("cursor").selected,
        before
    );
    state.handle_input_bytes(b"j");
    let release = state.handle_input_bytes(b"\x1b[106;1:3u");
    assert!(release.requests.is_empty());
    assert!(release.actions.is_empty());
}

#[test]
fn unified_sidebar_disabled_config_or_mobile_layout_exits_navigation() {
    let mut state = tree_state(2);
    enter(&mut state);
    state.config.sidebar_unified_tree = false;
    state.reconcile_sidebar_navigation();
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.sidebar_navigation.is_none());
    state.config.sidebar_unified_tree = true;
    enter(&mut state);
    state.compose(20, 20).expect("mobile frame");
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.sidebar_navigation.is_none());
}

#[test]
fn unified_sidebar_popup_cancellation_is_not_resurrected_by_snapshots() {
    let mut state = tree_state(2);
    enter(&mut state);
    state.set_pane_surface(surface_with_popup());
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.sidebar_navigation.is_none());
    state.set_snapshot(Box::new(populated(2)));
    assert_eq!(state.mode, ClientShellMode::Terminal);
    assert!(state.sidebar_navigation.is_none());
}

#[test]
fn unified_sidebar_filters_and_reordering_share_render_navigation_targets() {
    let mut state = tree_state(2);
    state.set_test_endpoint_agent_view(&ClientEndpointId::Local, Some(current_workspace_view()));
    state.compose(110, 30).expect("filtered frame");
    assert_eq!(state.hits.endpoint_agents.len(), 1);
    enter(&mut state);
    state.handle_input_bytes(b"j");
    assert_eq!(
        state
            .sidebar_navigation
            .as_ref()
            .expect("cursor")
            .selected
            .pane_id,
        "pane_1"
    );
    let mut next = populated(2);
    next.agents.reverse();
    state.set_snapshot(Box::new(next));
    state.compose(110, 30).expect("reordered frame");
    assert_eq!(
        state
            .sidebar_navigation
            .as_ref()
            .expect("cursor")
            .selected
            .pane_id,
        "pane_1"
    );
}

#[test]
#[ignore = "manual composition scaling profile"]
fn unified_sidebar_render_scale_profile() {
    for count in [1, 15] {
        for enabled in [false, true] {
            let mut state = tree_state(count);
            state.config.sidebar_unified_tree = enabled;
            let start = std::time::Instant::now();
            for _ in 0..1000 {
                std::hint::black_box(state.compose(140, 45).expect("profile frame"));
            }
            eprintln!(
                "sidebar_composition agents={count} unified={enabled} ns/frame={}",
                start.elapsed().as_nanos() / 1000
            );
        }
    }
}
