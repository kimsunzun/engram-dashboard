use std::sync::Arc;

use engram_dashboard_command::{blocking_handler, CommandTable};

use super::handlers::{offloaded_handler, targeted_handler};
use super::layout_rows::verb_layout_get;
use super::library_verbs::{
    verb_agent_presets_set_collapse, verb_library_get, verb_library_navigate, verb_library_select,
    verb_library_set_collapse, verb_library_set_layout, verb_library_set_lock, verb_library_step,
};
use super::restore_verbs::{verb_restore_answer, verb_restore_status};
use super::settings_verbs::{
    verb_settings_get, verb_settings_open, verb_settings_reset, verb_settings_schema,
    verb_settings_set,
};
use super::show_verbs::{
    verb_agent_presets_open, verb_library_open, verb_library_reveal, verb_slot_focus_last,
    verb_slot_open_unique, OpenPresets, ShowBlocked,
};
use super::slot_verbs::{
    verb_resolve_spatial, verb_set_slot_content, verb_slot_assign_agent, verb_slot_close,
    verb_slot_collapse, verb_slot_expand, verb_slot_focus, verb_slot_popout, verb_slot_split,
    verb_split_list, verb_split_set_ratio,
};
use super::spawn_verb::SpawnInto;
use super::tab_verbs::{
    verb_tab_close, verb_tab_create, verb_tab_detach, verb_tab_dock, verb_tab_list, verb_tab_move,
    verb_tab_rename, verb_tab_switch,
};
use super::window_verbs::{
    show_all_reply, unload_all_reply, verb_window_act, verb_window_close, verb_window_create,
    verb_window_get_theme, verb_window_get_zoom, verb_window_list, verb_window_set_theme,
    verb_window_set_zoom, CloseWindow,
};
use super::{
    AgentPresetsSetCollapseArgs, LibraryViewBackArgs, LibraryViewBackOk, LibraryViewForwardArgs,
    LibraryViewForwardOk, LibraryViewGetArgs, LibraryViewNavigateArgs, LibraryViewSelectArgs,
    LibraryViewSetCollapseArgs, LibraryViewSetLayoutArgs, LibraryViewSetLockArgs,
    RestoreAnswerArgs, RestoreStatusArgs, SettingsGetArgs, SettingsResetArgs, SettingsSchemaArgs,
    SettingsSetArgs, ShellPorts, SlotResolveSpatialArgs, SplitListArgs, SplitSetRatioArgs,
    TabCreateArgs, TabListArgs, WindowCloseArgs, WindowCreateArgs, WindowEnterFullScreenArgs,
    WindowEnterFullScreenOk, WindowExitFullScreenArgs, WindowExitFullScreenOk, WindowGetThemeArgs,
    WindowGetZoomArgs, WindowHideAllArgs, WindowHideAllOk, WindowListArgs, WindowMaximizeArgs,
    WindowMaximizeOk, WindowMinimizeArgs, WindowMinimizeOk, WindowRaiseArgs, WindowRaiseOk,
    WindowSetThemeArgs, WindowSetZoomArgs, WindowShowAllArgs, WindowUnloadAllArgs,
    WindowUnmaximizeArgs, WindowUnmaximizeOk, COMMAND_SPECS,
};
use crate::layout::window_ctl::{Activation, HideOrigin, WindowAction};

/// Assembles the shell's command table — ★the only place where real handler objects come in★ (rule T-1); growing commands changes the declaration block and one line here, not the assembly site (`Shell::connect`).
// ADR-0155
pub fn make_table(ports: ShellPorts) -> CommandTable {
    let ports = Arc::new(ports);
    let mut table = CommandTable::new(COMMAND_SPECS);

    let p = Arc::clone(&ports);
    table.plug(
        "tab.create",
        blocking_handler(move |args: TabCreateArgs| verb_tab_create(&p, args)),
    );
    table.plug("tab.switch", targeted_handler(&ports, verb_tab_switch));
    table.plug("tab.close", targeted_handler(&ports, verb_tab_close));
    table.plug("tab.rename", targeted_handler(&ports, verb_tab_rename));
    let p = Arc::clone(&ports);
    table.plug(
        "tab.list",
        blocking_handler(move |args: TabListArgs| verb_tab_list(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.create",
        blocking_handler(move |_: WindowCreateArgs| verb_window_create(&p)),
    );
    // Verbs calling the window state port: the real object waits on main thread work (`window.close` waits for hiding all when it is main; `window.list` reads the OS state per window). (TRD S26-window-chrome §5-2)
    let p = Arc::clone(&ports);
    table.plug(
        "window.close",
        Arc::new(CloseWindow {
            ports: Arc::clone(&ports),
            tab_windows: offloaded_handler(move |args: WindowCloseArgs| {
                verb_window_close(&p, args)
            }),
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.list",
        offloaded_handler(move |_: WindowListArgs| verb_window_list(&p)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.minimize",
        offloaded_handler(move |args: WindowMinimizeArgs| {
            verb_window_act(&p, &args.window, WindowAction::Minimize).map(|_| WindowMinimizeOk {})
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.maximize",
        offloaded_handler(move |args: WindowMaximizeArgs| {
            verb_window_act(&p, &args.window, WindowAction::Maximize).map(|applied| {
                WindowMaximizeOk {
                    deferred: applied.deferred,
                }
            })
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.unmaximize",
        offloaded_handler(move |args: WindowUnmaximizeArgs| {
            verb_window_act(&p, &args.window, WindowAction::Unmaximize).map(|applied| {
                WindowUnmaximizeOk {
                    deferred: applied.deferred,
                }
            })
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.raise",
        offloaded_handler(move |args: WindowRaiseArgs| {
            verb_window_act(&p, &args.window, WindowAction::Raise).map(|applied| WindowRaiseOk {
                shown_all: applied.shown_all,
                focused: applied.focused,
                pending: applied.pending,
            })
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.enterFullScreen",
        offloaded_handler(move |args: WindowEnterFullScreenArgs| {
            verb_window_act(&p, &args.window, WindowAction::EnterFullScreen)
                .map(|_| WindowEnterFullScreenOk {})
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.exitFullScreen",
        offloaded_handler(move |args: WindowExitFullScreenArgs| {
            verb_window_act(&p, &args.window, WindowAction::ExitFullScreen)
                .map(|_| WindowExitFullScreenOk {})
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.hideAll",
        offloaded_handler(move |_: WindowHideAllArgs| {
            p.control.hide_all(HideOrigin::Command);
            Ok(WindowHideAllOk {})
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.showAll",
        offloaded_handler(move |_: WindowShowAllArgs| {
            show_all_reply(p.control.show_all(Activation::NoSteal))
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.unloadAll",
        offloaded_handler(move |_: WindowUnloadAllArgs| unload_all_reply(p.control.unload_all())),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.getTheme",
        blocking_handler(move |args: WindowGetThemeArgs| verb_window_get_theme(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.setTheme",
        blocking_handler(move |args: WindowSetThemeArgs| verb_window_set_theme(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.getZoom",
        blocking_handler(move |args: WindowGetZoomArgs| verb_window_get_zoom(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "window.setZoom",
        blocking_handler(move |args: WindowSetZoomArgs| verb_window_set_zoom(&p, args)),
    );
    table.plug("slot.split", targeted_handler(&ports, verb_slot_split));
    table.plug("slot.close", targeted_handler(&ports, verb_slot_close));
    let p = Arc::clone(&ports);
    table.plug(
        "split.setRatio",
        blocking_handler(move |args: SplitSetRatioArgs| verb_split_set_ratio(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "split.list",
        blocking_handler(move |args: SplitListArgs| verb_split_list(&p, args)),
    );
    table.plug("slot.popout", targeted_handler(&ports, verb_slot_popout));
    table.plug("slot.focus", targeted_handler(&ports, verb_slot_focus));
    table.plug("slot.expand", targeted_handler(&ports, verb_slot_expand));
    table.plug(
        "slot.collapse",
        targeted_handler(&ports, verb_slot_collapse),
    );
    table.plug(
        "slot.assignAgent",
        targeted_handler(&ports, verb_slot_assign_agent),
    );
    table.plug(
        "layout.setSlotContent",
        targeted_handler(&ports, verb_set_slot_content),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "slot.resolveSpatial",
        blocking_handler(move |args: SlotResolveSpatialArgs| verb_resolve_spatial(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "settings.get",
        blocking_handler(move |args: SettingsGetArgs| verb_settings_get(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "settings.set",
        offloaded_handler(move |args: SettingsSetArgs| verb_settings_set(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "settings.reset",
        offloaded_handler(move |args: SettingsResetArgs| verb_settings_reset(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "settings.schema",
        blocking_handler(move |args: SettingsSchemaArgs| verb_settings_schema(&p, args)),
    );
    // Blocking pool: a new settings window is built on this path (as `tab.detach` · new-window `slot.popout`).
    table.plug(
        "settings.open",
        targeted_handler(&ports, verb_settings_open),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "restore.status",
        blocking_handler(move |_: RestoreStatusArgs| Ok(verb_restore_status(&p))),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "restore.answer",
        offloaded_handler(move |args: RestoreAnswerArgs| verb_restore_answer(&p, args)),
    );
    // Spawning is a daemon round trip, so it cannot use `blocking_handler` (that adapter requires the body to run to the end on the first poll).
    table.plug(
        "agent.spawnInto",
        Arc::new(SpawnInto {
            ports: Arc::clone(&ports),
        }),
    );
    table.plug("tab.move", targeted_handler(&ports, verb_tab_move));
    table.plug("tab.dock", targeted_handler(&ports, verb_tab_dock));
    table.plug("tab.detach", targeted_handler(&ports, verb_tab_detach));
    table.plug("layout.get", targeted_handler(&ports, verb_layout_get));
    // Blocking pool: these bring a window forward through the window state port (as `settings.open`).
    table.plug(
        "slot.openUnique",
        targeted_handler(&ports, verb_slot_open_unique),
    );
    table.plug(
        "slot.focusLast",
        targeted_handler(&ports, verb_slot_focus_last),
    );
    table.plug(
        "libraryView.open",
        targeted_handler(&ports, verb_library_open),
    );
    table.plug(
        "libraryView.reveal",
        targeted_handler(&ports, verb_library_reveal),
    );
    table.plug(
        "agentPresets.open",
        Arc::new(OpenPresets {
            ports: Arc::clone(&ports),
            in_area: targeted_handler(&ports, verb_agent_presets_open),
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.navigate",
        blocking_handler(move |args: LibraryViewNavigateArgs| verb_library_navigate(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.back",
        blocking_handler(move |args: LibraryViewBackArgs| {
            verb_library_step(&p, args.number, false)
                .map(|(moved, state)| LibraryViewBackOk { moved, state })
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.forward",
        blocking_handler(move |args: LibraryViewForwardArgs| {
            verb_library_step(&p, args.number, true)
                .map(|(moved, state)| LibraryViewForwardOk { moved, state })
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.select",
        blocking_handler(move |args: LibraryViewSelectArgs| verb_library_select(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.setLock",
        blocking_handler(move |args: LibraryViewSetLockArgs| verb_library_set_lock(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.setLayout",
        blocking_handler(move |args: LibraryViewSetLayoutArgs| verb_library_set_layout(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.get",
        blocking_handler(move |args: LibraryViewGetArgs| verb_library_get(&p, args)),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "libraryView.setCollapse",
        blocking_handler(move |args: LibraryViewSetCollapseArgs| {
            verb_library_set_collapse(&p, args)
        }),
    );
    // A daemon round trip, as `agent.spawnInto`.
    table.plug(
        "agentPresets.showBlocked",
        Arc::new(ShowBlocked {
            ports: Arc::clone(&ports),
        }),
    );
    let p = Arc::clone(&ports);
    table.plug(
        "agentPresets.setCollapse",
        blocking_handler(move |args: AgentPresetsSetCollapseArgs| {
            verb_agent_presets_set_collapse(&p, args)
        }),
    );

    table
}
