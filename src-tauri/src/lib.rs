mod agents;
mod apps;
mod arrangement;
mod asker;
mod banners;
mod app_updater;
mod artifacts;
mod bridge;
mod clipboard;
mod containment;
pub mod discussions;
mod dnd;
mod dock_window;
mod downloads;
mod fd_limit;
mod forgotten;
mod fswatch;
mod fs_beneath;
mod fs_claim;
#[cfg(feature = "host-harness")]
pub mod harness;
mod head_watch;
mod http;
mod links;
mod logging;
mod mcp;
mod menu;
mod migration;
mod paths;
mod plugin_http;
mod plugin_permissions;
mod plantings_migration;
mod plugin_projects;
mod cwd_arm;
mod plugins_fs;
mod plugins_fs_write;
mod plugins_sqlite;
mod pointer;
mod ports;
mod project_fs;
mod file_preview;
mod project_git;
mod project_roots;
#[cfg(target_os = "macos")]
mod quit_signal;
mod release_version;
mod session_tail;
mod sessions;
mod roles;
mod rpc_child;
mod run_bounded;
mod skills;
mod tasks;
mod unix_door;
mod voice;
mod git_operations;
mod history;
mod recent_folders;
mod journal;
mod exec_once;
mod keyed_locks;
mod lifecycle;
mod limits;
mod model_catalog;
mod session_machine;
mod service_client;

#[path = "../../plugins/native.rs"]
mod native_plugins;

pub fn run_service_client_if_requested() {
    service_client::run_if_waiting();
}
mod single;
mod state;
mod terminal_core;
#[cfg(any(test, feature = "host-harness"))]
mod test_app;
mod usage;
mod usage_restore;
mod window_frame;
mod worktree;
mod worktree_arm;

use keepdeck_model_catalog::infrastructure::doors::ModelCatalogs;
use keepdeck_usage::domain::port::PriceList;
use keepdeck_usage::infrastructure::price_list::ModelsDev;
use serde::Serialize;
use tauri::Manager as _;

/// Build/runtime info surfaced to the deck UI.
///
/// Doubles as the IPC smoke test for the skeleton: if the UI can render this,
/// the React <-> Rust bridge is wired. Real fleet/observability commands land
/// on top of this same handler.
#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    /// Whether the updater plugin is configured — true only for release
    /// builds (the config lives in the tauri.release.conf.json overlay).
    /// The frontend keys its whole update flow off this flag.
    pub updater: bool,
}

impl AppInfo {
    fn current(updater: bool) -> Self {
        Self {
            name: "KeepDeck".to_string(),
            version: release_version::current(),
            updater,
        }
    }
}

#[tauri::command]
fn app_info<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> AppInfo {
    AppInfo::current(app.config().plugins.0.contains_key("updater"))
}

// The shim entry points main() consults before booting Tauri (mcp/shim.rs).
pub use mcp::shim::{run as run_mcp_shim, shim_mode as mcp_shim_mode};
pub use usage_restore::run_usage_restore_if_requested;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // First, before any thread or terminal exists: every terminal, socket and
    // watcher shares this budget, and every agent spawned inherits it. Said
    // in the log once the log is up, in `setup`.
    let open_files = fd_limit::raise();
    // The environment plugins' declarations resolve against is the one the
    // app was launched with: taken now, before anything could change it.
    plugin_permissions::host_environment();
    // Then the question asked before anything touches the settings folder:
    // may this process own it. A copy on a folder another one holds brings
    // that one to the front, or says why it could not, and ends here before
    // it has written a byte into it.
    let context = tauri::generate_context!();
    let home = single::own_home(&context.config().identifier);
    // Trim past runs' log files before the plugin opens this run's own.
    let collected = logging::collect_garbage();
    let builder = tauri::Builder::default()
        .plugin(logging::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_process::init())
        .register_uri_scheme_protocol(plugins_fs::EXTERNAL_PLUGIN_SCHEME, |ctx, request| {
            let origin = plugins_fs::window_origin(ctx.app_handle(), ctx.webview_label());
            let sources = ctx.app_handle().state::<plugins_fs::PluginSources>();
            plugins_fs::handle_request(&sources, &origin, &request)
        })
        .menu(menu::build)
        .on_menu_event(|app, event| menu::handle_event(app, event.id().as_ref()));
    // The page's web content process dying ends its page life for the
    // terminals too, and the page is loaded again — by this hook alone:
    // without it the window would stay blank.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        dock_window::page_gone(webview.app_handle(), webview.label());
        git_operations::page_gone(webview.app_handle(), webview.label());
        if webview.label() == window_frame::MAIN {
            terminal_core::web_content_gone(webview);
        }
    });
    let outside = Outside { prices: Some(std::sync::Arc::new(ModelsDev::default())), waits: WAITS };
    compose(builder, move |app| {
        logging::install_panic_hook();
        logging::banner();
        // LaunchServices is to know this bundle before the page sends the
        // first banner, which asks macOS for the notification center. This
        // does not ask for it. The window and its webview are not built yet:
        // the window's machine asks the main thread to build them
        // (`window_frame`), and the main thread is in `setup` until it
        // ends. So being early in `setup` is not what keeps us ahead of
        // that first banner — the main thread has not yielded to the run
        // loop yet, so no frontend code has executed. Anything added above
        // this line that pumps the run loop (a modal, a main-thread drain)
        // would let the window be built and its page send one first.
        #[cfg(target_os = "macos")]
        keepdeck_banners::infrastructure::register();
        // The updater's config (pubkey + endpoints) lives only in the
        // release overlay (tauri.release.conf.json); a dev build carries
        // no `plugins.updater` section and the plugin refuses to init
        // without one, so it is registered only when configured. The
        // frontend treats the plugin's absence as "updates disabled".
        if app.config().plugins.0.contains_key("updater") {
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
        }
        if collected > 0 {
            log::info!("log gc: removed {collected} old file(s)");
        }
        open_files.log();
        // A signal that ends the app is a quit: the first SIGTERM, SIGINT or
        // SIGHUP asks Tauri's exit, which reaches the handler in `.run` below
        // as ExitRequested and Exit — what it cleans up on for every quit.
        #[cfg(target_os = "macos")]
        {
            let quitting = app.handle().clone();
            if let Err(error) = quit_signal::route(move |signal| {
                log::info!("quit: signal {signal} asks the app to quit");
                quitting.exit(0);
            }) {
                log::warn!("quit signals: not routed, a signal ends the app without its quit: {error}");
            }
        }
        // Image pastes leave temp PNGs a pane's CLI reads asynchronously —
        // they can only be reaped at the NEXT startup, here.
        clipboard::sweep_stale_clipboard_files();
        // Adopt state a legacy install left in the identifier-keyed
        // dirs — before the webview boots and asks for the deck, and
        // before it can enable the artifacts store: that adoption
        // moves a tree only into an EMPTY seat, so an enable that
        // claimed the home's store first would make the legacy one
        // unadoptable forever. Setup runs to completion before the
        // webview gets the loop, which is what keeps the order.
        migration::run(app.handle());
        // What builds before plugin API 73 planted in pane directories
        // goes before the webview restores a pane: each one's plugin
        // declares what it still needs the moment it starts.
        plantings_migration::run();
        Ok(())
    }, home, terminal_core::window_display, window_frame::screens, window_frame::page_of, outside)
    .build(context)
    .expect("error while building tauri application")
    .run(on_run_event);
}

/// The windowed app's run events: on its way out, what it started goes too.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: tauri::RunEvent) {
    if let tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::Destroyed, .. } = &event {
        dock_window::destroyed(app, label);
    }
    // The app is going — take the agents with it.
    //
    // Nothing ever did this. Dropping the window closes each PTY, which
    // hangs up the terminal and nothing more: a CLI that owns its own
    // children lives on, orphaned, holding whatever it held. It is
    // invisible until the next launch, when codex finds "an active
    // writer" on the rollout it wants to resume — the writer being the
    // codex the last run left behind.
    //
    // Both events, because the ways out differ: `Exit` comes on every one,
    // and is all the menu's Quit (NSApp terminate:) sends; `ExitRequested`
    // comes first when the last window closes or the app asks its own exit
    // — a SIGTERM, SIGINT or SIGHUP among them (`quit_signal`, routed in
    // setup). Whichever comes second finds nothing to do ([`stop_children`]).
    //
    // A restart says first, in the settings folder's lock, that this copy is
    // leaving: Tauri starts the replacement before this process is gone, and
    // the replacement waits for a leaving copy where it would yield to a
    // running one.
    if let tauri::RunEvent::ExitRequested { code, .. } = event {
        use keepdeck_lifecycle::domain::single::{exit_kind, ExitKind};
        if exit_kind(code) == ExitKind::Restart {
            app.state::<lifecycle::Lifecycle>().leaving();
        }
    }
    if matches!(
        event,
        tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
    ) {
        stop_children(app);
    }
}

/// How long the helpers still running at the exit are given to go once
/// asked, before they are killed: git and a CLI's probe go at once.
const HELPER_STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// The app is going: what it started goes with it — the agents its session
/// table holds, the plugins' rpc servers, and then every helper still
/// running (`keepdeck_proc`: a git, a bounded run, a server the pool could
/// not stop), each with what it started; none starts after. Nothing else
/// stops them: the app ends by `process::exit`, which runs no Drop, the
/// pool's among them, and the threads that hold a helper's deadline die with
/// it — and a server need not end as its stdin closes: codex app-server was
/// seen alive after the app. Then the ledger books what it was handed, for as
/// long as a quit may wait. The terminals close last: that waits for their
/// history's file work with no limit, and an app killed while a disk hangs
/// must leave none of the others running, nor their usage unbooked. Each stop
/// is final and empties what it stops: asked again, it finds nothing to do.
fn stop_children<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    app.state::<session_machine::SessionMachine>().shutdown();
    app.state::<rpc_child::RpcChildPool>().shutdown();
    keepdeck_proc::stop_all(HELPER_STOP_GRACE);
    app.state::<usage::UsageState>().settle();
    if let Some(core) = app.try_state::<terminal_core::TerminalCore>() {
        core.shutdown();
    }
}

/// How long the app waits for what it does not hear of.
#[derive(Clone, Copy)]
struct Waits {
    /// For an agent asked to stop, before it is made to.
    stop_grace: std::time::Duration,
    /// For another change of the window, before it is settled.
    window_quiet: std::time::Duration,
    /// Between two reads of a session's file it follows.
    tail_poll: std::time::Duration,
}

/// The app's.
const WAITS: Waits = Waits {
    stop_grace: keepdeck_pty_sessions::domain::sessions::STOP_GRACE,
    window_quiet: keepdeck_window::domain::machine::QUIET,
    tail_poll: session_tail::POLL_INTERVAL,
};

/// What the app is given of the world it runs in, the harness and the tests
/// saying their own.
struct Outside {
    /// The makers' prices; without a list nothing is asked of the network.
    prices: Option<std::sync::Arc<dyn PriceList>>,
    waits: Waits,
}

/// The app's own composition: the state it manages, what its setup starts
/// for the commands to reach — the bridge, the gates, the sessions and
/// lifecycle machines — and its one list of commands. Built on the window's
/// builder by [`run`], whose `shell` runs first in setup: what only the
/// windowed app does — its banner and notifications, the updater, the legacy
/// migrations. `home` is the settings folder this copy
/// owns — its claim and its lifecycle journal — taken before anything else
/// ran ([`single`]): there is no app without it. `window` says how the
/// window's terminal display is attached: below the page in the windowed
/// app, a recording on the host harness's pipe. `screens` reads the screens
/// connected as the app's window is built: Tauri's monitors in the windowed
/// app; on the test runtime, which has none, the harness's own list.
/// `page` measures the part of the window's web view its page is laid out
/// in: AppKit's content layout rect in the windowed app; the whole view on
/// the test runtime, whose window has no title bar. `outside` is the list
/// of prices it asks and how long it waits for what it does not hear of: the
/// app's own, but on the harness, whose tests say theirs.
fn compose<R: tauri::Runtime>(
    builder: tauri::Builder<R>,
    shell: impl FnOnce(&mut tauri::App<R>) -> Result<(), Box<dyn std::error::Error>> + Send + 'static,
    home: single::Owned,
    window: impl FnOnce(&tauri::AppHandle<R>) -> Box<dyn terminal_core::WindowDisplay> + Send + 'static,
    screens: impl Fn(&tauri::AppHandle<R>) -> Vec<keepdeck_window::domain::frame::Screen>
        + Send
        + Sync
        + 'static,
    page: impl Fn(
            &tauri::WebviewWindow<R>,
            keepdeck_window::domain::frame::Size,
        ) -> tauri::Result<keepdeck_window::domain::frame::Size>
        + Send
        + Sync
        + 'static,
    outside: Outside,
) -> tauri::Builder<R> {
    let Outside { prices, waits } = outside;
    let mcp_accounts = keepdeck_mcp_connections::Accounts::new(paths::mcp_library());
    builder
        .manage(keepdeck_window::infrastructure::dock::DockWindow::default())
        .on_page_load(|view, load| {
            if matches!(load.event(), tauri::webview::PageLoadEvent::Started) {
                git_operations::page_gone(view.app_handle(), view.label());
            }
        })
        .manage(state::DeckFile::default())
        .manage(history::HistoryIndex::default())
        .manage(artifacts::ArtifactsState::new())
        .manage(exec_once::OnceRunner::new())
        .manage(worktree::RepoLocks::default())
        .manage(skills::SkillsLocks::default())
        .manage(skills::SkillsLibraryLock::default())
        .manage(head_watch::HeadWatchers::default())
        .manage(session_tail::UsageTails::new(waits.tail_poll))
        .manage(rpc_child::RpcChildPool::default())
        .manage(plugins_fs::PluginSources::default())
        .manage(plugin_permissions::PluginGrants::default())
        .manage(plugin_projects::PluginDirsLock::default())
        .manage(project_fs::ProjectFsWatchers::default())
        .manage(project_git::ProjectGitWatchers::default())
        .manage(downloads::DownloadRegistry::default())
        .manage(app_updater::AppUpdaterState::default())
        .manage(voice::VoiceState::default())
        .manage(mcp::server::McpServer::default())
        .manage(mcp::bridge::McpBridge::with_accounts(mcp_accounts.clone()))
        .manage(mcp::library::McpLibraryLock::new(mcp_accounts))
        // The app's window's changes, told to its machine.
        .on_window_event(window_frame::on_window_event)
        .setup(move |app| {
            shell(app)?;
            // Stored data of the version before, after `shell` has adopted
            // what a legacy install left and before anything reads it. One
            // that cannot be moved stops the start: the app never goes on as
            // if the data were not there.
            project_roots::run()?;
            journal::upgrade()?;
            // The window's machine, before anything that needs the window:
            // it builds the window once setup is over.
            window_frame::start(app, screens, page, waits.window_quiet)?;
            // The arrangement's machine, with the window's least frame as
            // its reference: the page feeds it and asks it for frames.
            arrangement::start(app)?;
            let gate_app = app.handle().clone();
            app.manage(skills::GateRegistry::new(move || {
                gate_app
                    .state::<artifacts::ArtifactsState>()
                    .is_claimed()
            }));
            // The lifecycle machine: started once, on the settings folder's
            // claim, and held for the app's whole life.
            // The sessions machine first: the lifecycle's doors stop its
            // sessions and cancel at its start boundary. Its git doors take
            // the same repository locks as the rest of the app.
            let sessions = tauri::async_runtime::block_on(async move { session_machine::SessionMachine::start(waits.stop_grace) });
            let locks = app.state::<worktree::RepoLocks>().inner().clone();
            let stores = std::sync::Arc::new(lifecycle::AppStores::new(app.handle().clone()));
            let doors = std::sync::Arc::new(lifecycle::AppDoors::new(sessions.clone(), locks.clone(), stores));
            let discussions_db = home.claim.root().with_file_name("discussions.sqlite");
            let git_journal = home.claim.root().with_file_name("git-index.json");
            let lifecycle = tauri::async_runtime::block_on(async move { lifecycle::Lifecycle::start(doors, home) });
            // The sessions' watcher and the stores' commit gate hold the
            // machine's requester rather than look it up in the managed
            // state, so the order of `manage` calls cannot make either lose it.
            let usage = tauri::async_runtime::block_on(async { usage::UsageState::start(prices) });
            let roles = tauri::async_runtime::block_on(async { roles::RolesState::start() });
            session_machine::link(&sessions, lifecycle.requester(), usage.on_pane_over(), roles.on_terminal_over());
            // The stores' commit gate answers from the machine's forgotten set.
            let forgetting = lifecycle::MachineForgetting::new(lifecycle.requester());
            let gate = forgotten::Gate::new(forgetting);
            // The tasks' boards follow the machine's facts of their
            // projects, and write through the same gate.
            let states = lifecycle.requester().machine().state();
            let reviews = app.handle().clone();
            app.manage(discussions::Discussions::open(discussions_db, gate.clone(), states.clone(), sessions.machine.state())
                .with_wake(move || {
                    use tauri::Emitter;
                    let _ = reviews.emit_to(window_frame::MAIN, "review-published", ());
                }));
            app.state::<mcp::bridge::McpBridge>().native.owner.connect(
                app.state::<discussions::Discussions>().inner().clone(),
            );
            app.manage(file_preview::FilePreviews::new(lifecycle.requester()));
            let git_machine = lifecycle.requester();
            app.manage(tauri::async_runtime::block_on(async move { git_operations::start(git_machine, locks, git_journal) }));
            let tasks_gate = gate.clone();
            let carried_from = lifecycle.requester();
            let answer: tasks::Answer = std::sync::Arc::new(move |id, outcome| {
                carried_from.send(keepdeck_lifecycle::domain::machine::Event::Answered { id, outcome });
            });
            let tasks = tauri::async_runtime::block_on(async move {
                let tasks = tasks::TasksState::start(tasks_gate, states.clone());
                // Its commands to the boards (`lifecycle::CARRIED`).
                tasks.carry_lifecycle(states, answer);
                tasks
            });
            let limits = tauri::async_runtime::block_on(async { limits::LimitsState::start() });
            let model_catalogs = tauri::async_runtime::block_on(async { ModelCatalogs::start() });
            app.manage(lifecycle);
            app.manage(gate);
            app.manage(tasks);
            // The terminal core writes a Pane session's PTY through the
            // sessions machine's doors, and the clipboard through its
            // plugin; it attaches the window's display at the page's claim.
            // What the display says a hole's cells are counted with goes to
            // the arrangement's machine, in the call the display says it in.
            let clipboard = terminal_core::PluginClipboard::start(app.handle().clone())?;
            let cell_app = app.handle().clone();
            let core = terminal_core::TerminalCore::new(
                sessions.clone(),
                std::sync::Arc::new(clipboard),
                window(app.handle()),
                Box::new(move |cell| {
                    cell_app
                        .state::<keepdeck_arrangement::infrastructure::Arrangement>()
                        .cell(cell)
                }),
            );
            // While the window is not settled, the terminals keep their
            // sizes: told at once, before the page's first claim.
            let frame = app.state::<keepdeck_window::infrastructure::WindowFrame>();
            window_frame::freeze_terminals(&frame, core.clone());
            core.start_history(app.handle());
            app.manage(core);
            app.manage(sessions);
            app.manage(roles);
            app.manage(limits);
            app.manage(model_catalogs);
            app.manage(usage);
            // The CLI bridge: agents report their session ids through this
            // run's door, which asks the sessions machine of every sender —
            // so it opens only now. The lock and the door live as managed
            // state for the app's lifetime.
            let bridge = bridge::start(app.handle())?;
            app.manage(bridge);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            discussions::bridge::review_notices,
            discussions::review::review_git,
            discussions::review::recorded::review_recorded,
            discussions::review::recorded::cancel_recorded_review_read,
            discussions::input::review_inputs,
            discussions::mail::review_mail,
            discussions::storage::discussion_storage,
            git_operations::git_operations_bind,
            git_operations::git_operations_revoke,
            git_operations::git_operations_discover,
            git_operations::git_operations_setup,
            git_operations::git_operations_cancel_setup,
            git_operations::git_operations_snapshot,
            git_operations::git_operations_commit_requirements,
            git_operations::git_operations_plan_contact,
            git_operations::git_operations_inspect_contact,
            git_operations::git_operations_sync_options,
            git_operations::git_operations_start_sync,
            git_operations::git_operations_cancel_sync,
            git_operations::git_operations_cancel_contact,
            git_operations::git_operations_acknowledge_push,
            git_operations::git_operations_plan_commit,
            git_operations::git_operations_publish_commit,
            git_operations::git_operations_cancel_commit,
            git_operations::git_operations_commit,
            git_operations::git_operations_prepare_index,
            git_operations::git_operations_decide_index,
            git_operations::git_operations_graph,
            git_operations::git_operations_graph_window,
            git_operations::git_operations_search,
            git_operations::git_operations_branch_summary,
            git_operations::git_operations_tree,
            git_operations::git_operations_changes,
            git_operations::git_operations_range,
            git_operations::git_operations_export_patch,
            git_operations::git_operations_compare_commit,
            git_operations::git_operations_file,
            git_operations::git_operations_file_trace,
            git_operations::git_operations_compare_local,
            git_operations::git_operations_cancel_comparison,
            git_operations::git_operations_conflict,
            git_operations::git_operations_save_resolution,
            git_operations::git_operations_plan_integration,
            git_operations::git_operations_worktrees,
            git_operations::git_operations_project_worktrees,
            git_operations::git_operations_plan_worktree,
            git_operations::git_operations_submodules,
            git_operations::git_operations_plan_submodule,
            git_operations::git_operations_discard_points,
            git_operations::git_operations_plan_discard,
            git_operations::git_operations_export_recovery,
            git_operations::git_operations_reset_points,
            git_operations::git_operations_plan_reset,
            git_operations::git_operations_stashes,
            git_operations::git_operations_plan_stash,
            git_operations::git_operations_tag,
            git_operations::git_operations_plan_tag,
            git_operations::git_operations_reflog,
            git_operations::git_operations_remotes,
            git_operations::git_operations_plan_remote,
            git_operations::git_operations_plan_branch,
            git_operations::git_operations_start_plan,
            git_operations::git_operations_apply_conflict,
            git_operations::git_operations_wait,
            banners::banner_show,
            banners::banner_permission,
            banners::banner_permission_ask,
            pointer::pointer_in_window,
            pointer::pointer_on_window,
            pointer::double_click_interval,
            app_updater::app_update_check,
            app_updater::app_update_install,
            app_updater::app_update_discard,
            arrangement::arrangement_feed,
            arrangement::arrangement_ask,
            arrangement::arrangement_subscribe,
            arrangement::arrangement_frame,
            arrangement::arrangement_tile,
            arrangement::arrangement_track,
            arrangement::arrangement_zones,
            window_frame::window_subscribe,
            dock_window::close_dock_window,
            dock_window::focus_dock_preview,
            agents::agents_detect,
            agents::agents_probe_version,
            artifacts::artifacts_enable,
            artifacts::artifacts_disable,
            artifacts::artifact_publish,
            artifacts::artifact_list,
            artifacts::artifact_versions,
            artifacts::artifact_read,
            artifacts::artifact_delete,
            artifacts::artifact_resolve_urls,
            tasks::tasks_enable,
            tasks::tasks_subscribe,
            tasks::tasks_open,
            tasks::tasks_intent,
            tasks::tasks_read,
            tasks::tasks_find,
            tasks::tasks_search,
            tasks::tasks_palette_search,
            tasks::tasks_task,
            tasks::tasks_new_blockers,
            tasks::tasks_measure,
            tasks::tasks_measure_label,
            tasks::tasks_status,
            tasks::tasks_restore_backup,
            tasks::tasks_start_empty,
            bridge::bridge_nudge,
            bridge::bridge_pane_dir,
            bridge::bridge_reply,
            lifecycle::lifecycle_subscribe,
            lifecycle::lifecycle_boot_handshake,
            lifecycle::lifecycle_intent,
            lifecycle::lifecycle_lease,
            lifecycle::lifecycle_exit_observed,
            lifecycle::lifecycle_start_facts,
            lifecycle::lifecycle_release,
            lifecycle::lifecycle_applied,
            lifecycle::lifecycle_hook_ended,
            lifecycle::lifecycle_deck_saved,
            lifecycle::lifecycle_preview,
            lifecycle::lifecycle_resume_offers,
            lifecycle::lifecycle_folder_usage,
            lifecycle::lifecycle_preview_folder_change,
            lifecycle::lifecycle_preview_team_target,
            lifecycle::lifecycle_mcp_worktrees,
            lifecycle::lifecycle_preview_mcp_team,
            lifecycle::lifecycle_check_team_share,
            lifecycle::lifecycle_begin_detach,
            lifecycle::lifecycle_claims,
            lifecycle::lifecycle_location,
            session_machine::pty_open,
            session_machine::pty_service_preparation,
            session_machine::pty_write,
            session_machine::pty_resize,
            session_machine::pty_stop,
            terminal_core::term_claim,
            terminal_core::term_layout,
            terminal_core::term_input,
            terminal_core::term_copy,
            terminal_core::term_select,
            terminal_core::term_search,
            terminal_core::term_link,
            terminal_core::term_wheel,
            terminal_core::term_history_limit,
            terminal_core::term_history_usage,
            terminal_core::term_clean_history,
            terminal_core::pty_release,
            apps::list_applications,
            clipboard::clipboard_image_to_temp,
            dnd::paths_are_images,
            downloads::download_start,
            downloads::download_cancel,
            downloads::download_exists,
            downloads::download_remove,
            downloads::plugin_adopt_legacy_downloads,
            links::open_url,
            links::resolve_link_path,
            links::open_path,
            links::open_path_with,
            mcp::mcp_enable,
            mcp::mcp_disable,
            mcp::mcp_respond,
            mcp::mcp_admit,
            mcp::mcp_review_seats,
            mcp::mcp_restart,
            mcp::mcp_connection_command,
            mcp::library::mcp_login,
            mcp::library::mcp_login_cancel,
            mcp::library::mcp_login_discard,
            mcp::library::mcp_login_status,
            mcp::library::mcp_library_list,
            mcp::library::mcp_library_save,
            mcp::library::mcp_library_delete,
            mcp::library::mcp_library_rename,
            state::deck_connect,
            state::deck_state_load,
            state::deck_state_save,
            state::deck_state_quarantine,
            state::settings_load,
            state::settings_save,
            state::settings_quarantine,
            state::settings_snapshot,
            usage::usage_subscribe,
            usage::usage_ask,
            usage::usage_page_listens,
            usage::usage_awards_shown,
            usage::usage_digest_shown,
            usage::usage_reported,
            usage::usage_bound,
            usage::usage_teams_known,
            usage::usage_book_calls,
            usage::usage_since,
            usage::usage_backups,
            usage::usage_saved_totals,
            usage::usage_page_reads,
            usage::usage_files_read,
            usage::usage_end_answered,
            usage::usage_repair_apply,
            usage::usage_repair_keep,
            usage::usage_repair_undo,
            limits::limits_subscribe,
            limits::limits_source,
            limits::limits_agent_runs,
            limits::limits_page_hidden,
            limits::limits_claim,
            limits::limits_pane_anew,
            limits::limits_read_ended,
            limits::limits_announced,
            limits::limits_peaks,
            model_catalog::model_catalog_subscribe,
            model_catalog::model_catalog_source,
            model_catalog::model_catalog_read_ended,
            model_catalog::model_catalog_ask,
            journal::journal_load,
            journal::journal_append,
            journal::journal_compact,
            journal::journal_prune,
            history::index_refs,
            history::index_upsert,
            history::index_merge_store,
            history::index_carry,
            history::index_prune,
            history::index_search,
            history::index_lookup,
            history::index_mentions,
            recent_folders::recent_folders,
            plugins_sqlite::plugins_sqlite_query,
            plugins_fs_write::plugins_fs_write_mkdir,
            plugins_fs_write::plugins_fs_write_copy,
            plugins_fs_write::plugins_fs_write_file,
            plugins_fs_write::plugins_fs_write_append,
            plugins_fs_write::plugins_fs_write_remove,
            plugins_fs_write::plugins_fs_write_move,
            plugins_fs_write::plugins_fs_write_copy_dir,
            plugin_projects::plugin_project_dir,
            cwd_arm::cwd_arm,
            skills::skills_list,
            skills::skills_save,
            skills::skills_delete,
            skills::skills_rename,
            exec_once::exec_run_once,
            exec_once::exec_read,
            skills::skills_stage,
            roles::roles_subscribe,
            roles::roles_session,
            roles::roles_change,
            roles::roles_create,
            roles::roles_resolve,
            roles::roles_admit,
            roles::roles_carry,
            roles::roles_open,
            roles::roles_board_runners,
            roles::roles_preview,
            roles::roles_instructions,
            roles::roles_reassign,
            roles::roles_spawn,
            roles::roles_control,
            ports::ports_allocate,
            plugins_fs::plugins_scan,
            plugins_fs::plugin_resource_path,
            plugins_fs::plugin_external_resource_path,
            file_preview::project_access,
            file_preview::project_preview_open,
            file_preview::project_preview_render,
            file_preview::project_preview_cancel,
            project_fs::read::project_fs_read_dir,
            project_fs::read::project_fs_read_file,
            project_fs::images::project_fs_read_image,
            project_fs::watch::project_fs_watch,
            project_fs::watch::project_fs_unwatch,
            project_git::project_git_status,
            project_git::project_git_diff_file,
            project_git::project_git_file_at,
            project_git::project_git_history,
            project_git::project_git_branches,
            project_git::project_git_changed_files,
            project_git::project_git_watch,
            project_git::project_git_unwatch,
            sessions::session_spawn_context,
            voice::voice_engines,
            voice::voice_devices,
            voice::voice_capture_start,
            voice::voice_capture_stop,
            voice::voice_capture_cancel,
            worktree::worktree_inspect,
            worktree::worktree_probe,
            worktree::worktree_branches,
            worktree::worktree_list,
            head_watch::worktree_watch,
            head_watch::worktree_unwatch,
            session_tail::usage_watch_session_file,
            session_tail::usage_retarget_session_file,
            session_tail::usage_link_session_file,
            session_tail::usage_unwatch_session_file,
            session_tail::usage_read_store_cold,
            session_tail::usage_read_every_row,
            session_tail::usage_read_end,
            rpc_child::plugin_rpc_request,
            rpc_child::plugin_rpc_stop,
            plugin_permissions::plugin_permissions_resolve,
            plugin_permissions::plugin_permissions_forget,
            plugin_http::plugin_http_get,
        ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn app_info_reports_crate_identity() {
        let info = AppInfo::current(false);
        assert_eq!(info.name, "KeepDeck");
        assert_eq!(info.version, release_version::current());
        assert!(!info.updater, "dev builds must report the updater as absent");
    }

    /// The app composes on any runtime — on Tauri's test runtime as on the
    /// window's — which is what lets the host harness serve the page's tests
    /// from the app itself rather than from a copy of it.
    #[test]
    fn the_app_composes_on_the_test_runtime() {
        let home = tempfile::tempdir().unwrap();
        mock_app(home.path(), test_app::screens);
    }

    /// The app as `compose` builds it, on Tauri's test runtime, owning
    /// `home`, its window built among `screens`.
    pub(crate) fn mock_app(
        home: &Path,
        screens: impl Fn(
                &tauri::AppHandle<tauri::test::MockRuntime>,
            ) -> Vec<keepdeck_window::domain::frame::Screen>
            + Send
            + Sync
            + 'static,
    ) -> tauri::App<tauri::test::MockRuntime> {
        let window = |_: &tauri::AppHandle<_>| -> Box<dyn terminal_core::WindowDisplay> {
            Box::new(terminal_core::recording::RecordingWindow::new(|_| ()))
        };
        mock_app_showing(home, window, screens, test_app::page)
    }

    /// The app as `compose` builds it, on Tauri's test runtime, owning
    /// `home`, its window built among `screens`, its page measured by
    /// `page`, and its terminals shown on the display `window` says.
    pub(crate) fn mock_app_showing(
        home: &Path,
        window: impl FnOnce(
                &tauri::AppHandle<tauri::test::MockRuntime>,
            ) -> Box<dyn terminal_core::WindowDisplay>
            + Send
            + 'static,
        screens: impl Fn(
                &tauri::AppHandle<tauri::test::MockRuntime>,
            ) -> Vec<keepdeck_window::domain::frame::Screen>
            + Send
            + Sync
            + 'static,
        page: impl Fn(
                &tauri::WebviewWindow<tauri::test::MockRuntime>,
                keepdeck_window::domain::frame::Size,
            ) -> tauri::Result<keepdeck_window::domain::frame::Size>
            + Send
            + Sync
            + 'static,
    ) -> tauri::App<tauri::test::MockRuntime> {
        let crate::single::Admission::This(owned) = crate::single::enter(home) else {
            panic!("a free home")
        };
        compose(
            tauri::test::mock_builder(),
            |_| Ok(()),
            owned,
            window,
            screens,
            page,
            Outside { prices: None, waits: Waits { window_quiet: std::time::Duration::from_millis(50), ..WAITS } },
        )
        .build(test_app::context())
        .expect("the app builds on the test runtime")
    }

    /// Set in the copy of this test binary that plays the app's exit.
    const EXIT_COPY: &str = "KEEPDECK_EXIT_COPY";

    /// The app's exit stops what it started — in a copy of this test binary
    /// ([`exit_copy_plays_the_exit`]): the exit closes the helpers' register
    /// for the whole process, and this one runs the other tests.
    #[test]
    fn the_app_s_exit_stops_what_it_started() {
        let copy = std::process::Command::new(std::env::current_exe().expect("this test binary"))
            .args([
                "tests::exit_copy_plays_the_exit",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(EXIT_COPY, "1")
            .output()
            .expect("a copy of this test binary runs");
        let said = String::from_utf8_lossy(&copy.stdout);
        assert!(
            copy.status.success() && said.contains("exit copy: played"),
            "the copy failed its exit:\n{said}\n{}",
            String::from_utf8_lossy(&copy.stderr)
        );
    }

    /// The exit, played: on the test runtime, whose last window closing
    /// brings ExitRequested and then Exit, the run handler stops a helper
    /// running then with the child it started, and leaves nothing to start
    /// after it — not a plugin's rpc server (the pool the app manages is
    /// stopped), not a helper (the register is closed). The pool's and the
    /// register's own tests stop real children of every kind.
    #[test]
    fn exit_copy_plays_the_exit() {
        if std::env::var_os(EXIT_COPY).is_none() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let app = mock_app(home.path(), test_app::screens);
        let handle = app.handle().clone();

        let kid = home.path().join("kid");
        let mut helper = keepdeck_proc::spawn(std::process::Command::new("/bin/sh").args([
            "-c",
            &format!("sleep 30 & echo $! > '{}'; wait", kid.display()),
        ]))
        .expect("a helper starts before the exit");
        let started = std::time::Instant::now();
        let kid: libc::pid_t = loop {
            if let Some(pid) = std::fs::read_to_string(&kid)
                .ok()
                .and_then(|pid| pid.trim().parse().ok())
            {
                break pid;
            }
            assert!(
                started.elapsed().as_secs() < 5,
                "the helper never started its child"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        // Its owner reaps it, as a bounded run or git's engine does.
        let owner = std::thread::spawn(move || {
            let _ = helper.wait();
        });

        // Its one window, the one its machine built, goes: the test
        // runtime's way out.
        test_app::run_with_main_window(app, |_, _| (), on_run_event);

        let since = std::time::Instant::now();
        // SAFETY: kill(2) with no signal sends nothing; it only asks.
        while unsafe { libc::kill(kid, 0) } == 0 {
            if since.elapsed().as_secs() >= 1 {
                // SAFETY: the copy's own leftover, so it does not outlive it.
                unsafe { libc::kill(kid, libc::SIGKILL) };
                panic!("the helper's child outlived the exit");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        owner.join().unwrap();
        let refused = keepdeck_proc::spawn(&mut std::process::Command::new("/usr/bin/true"))
            .err()
            .expect("no helper starts after the exit");
        assert!(
            refused
                .get_ref()
                .is_some_and(|error| error.is::<keepdeck_proc::Quitting>()),
            "{refused:?}"
        );

        let server = serde_json::from_value(serde_json::json!({
            "id": "server",
            "command": "keepdeck-no-such-server",
            "args": [],
            "methods": ["read"],
        }))
        .expect("a server as a manifest declares it");
        let asked = rpc_child::plugin_rpc_request(
            handle.state(),
            handle.state(),
            None,
            "plugin".into(),
            server,
            "read".into(),
            None,
        );
        let refused = tauri::async_runtime::block_on(asked).unwrap_err();
        // The pool's own refusal: it tries no start the register would refuse.
        assert_eq!(refused, "refused: the app is quitting");
        println!("exit copy: played");
    }

    /// The host harness is the app as `compose` builds it, and must never
    /// write this machine's pasteboard: the terminals' Clipboard port writes
    /// through the clipboard plugin whenever the app has it, so the plugin
    /// is registered in `run` alone — neither in `compose` nor by the
    /// harness.
    #[test]
    fn the_harness_s_app_has_no_clipboard_plugin() {
        let src = strip_test_mods(include_str!("lib.rs"));
        let start = src.find("fn compose<").expect("compose");
        let open = start + src[start..].find('{').expect("compose's body");
        let mut depth = 0usize;
        let mut end = open;
        for (at, byte) in src.bytes().enumerate().skip(open) {
            match byte {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => continue,
            }
            if depth == 0 {
                end = at;
                break;
            }
        }
        let compose = &src[open..=end];
        assert!(
            compose.contains(".setup(") && compose.contains("PluginClipboard"),
            "the scan of compose broke: {} bytes",
            compose.len()
        );
        let run = &src[src.find("pub fn run()").expect("run")..];
        assert!(
            run.contains("tauri_plugin_clipboard_manager::init()"),
            "run registers it"
        );
        for (name, body) in [
            ("compose", compose),
            ("harness.rs", include_str!("harness.rs")),
        ] {
            assert!(
                !body.contains("tauri_plugin_clipboard_manager"),
                "{name} names the clipboard plugin: the host harness would write this machine's pasteboard"
            );
        }
    }

    /// A signal that ends the app is a quit: `run` hands SIGTERM, SIGINT and
    /// SIGHUP (`quit_signal`, whose tests send real ones) to Tauri's `exit`,
    /// whose ExitRequested and Exit are the events `.run`'s handler cleans up
    /// on, as for every quit — and nothing else ends the process there: an
    /// exit of its own would end it before those events reach the handler.
    /// Read from the source: the windowed app's own composition is the one
    /// seam no test runs.
    #[test]
    fn a_quit_signal_asks_the_app_s_exit() {
        let src = strip_test_mods(include_str!("lib.rs"));
        let start = src.find("pub fn run()").expect("run");
        let run = &src[start..src.find("fn compose<").expect("compose")];
        let routed = run
            .find("quit_signal::route(")
            .expect("run routes the quit signals");
        let quit = &run[routed..];
        let quit =
            &quit[quit.find('{').expect("the route's quit") + 1..quit.find("})").expect("its end")];
        let does: Vec<&str> = quit
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("log::"))
            .collect();
        assert_eq!(
            does,
            ["quitting.exit(0);"],
            "the quit signals end the app but by its exit:\n{quit}"
        );
    }

    /// The names a command is invoked by in `src`: the string literal a call
    /// to `invoke` (or a wrapper named `invoke…`) opens with, type arguments
    /// skipped however nested.
    fn invoked_names(src: &str) -> Vec<String> {
        let mut names = Vec::new();
        let bytes = src.as_bytes();
        let mut i = 0;
        while let Some(rel) = src[i..].find("invoke") {
            let start = i + rel;
            i = start + "invoke".len();
            let before = start.checked_sub(1).map(|k| bytes[k]);
            if before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'<') {
                let mut depth = 0usize;
                while j < bytes.len() {
                    match bytes[j] {
                        b'<' => depth += 1,
                        b'>' => {
                            depth -= 1;
                            if depth == 0 {
                                j += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
            }
            if bytes.get(j) != Some(&b'(') {
                continue;
            }
            let rest = src[j + 1..].trim_start();
            let Some(literal) = rest.strip_prefix('"') else { continue };
            if let Some(end) = literal.find('"') {
                let name = &literal[..end];
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                    names.push(name.to_string());
                }
            }
        }
        names
    }

    /// The commands the app registers: the paths in `generate_handler!`,
    /// by their final segment.
    fn registered_names(lib_src: &str) -> Vec<String> {
        let start = lib_src.find("tauri::generate_handler![").expect("the handler list");
        let list = &lib_src[start + "tauri::generate_handler![".len()..];
        let list = &list[..list.find(']').expect("the handler list's end")];
        list.split(',').map(|path| final_segment(path.trim()).to_string()).filter(|name| !name.is_empty()).collect()
    }

    /// Every command the page invokes is one the app registers. The page's
    /// calls and the app's list are each read from their own source, so no
    /// third list can drift from either; a name that drifts — a rename on
    /// one side — fails here instead of as "command not found" at run time.
    #[test]
    fn every_command_the_page_invokes_is_registered() {
        let registered = registered_names(include_str!("lib.rs"));
        assert!(registered.len() > 100, "handler scan: too few names, the scan broke: {}", registered.len());
        let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src");
        let mut missing: Vec<String> = Vec::new();
        let mut invoked = 0usize;
        let mut stack = vec![page];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("reading {dir:?}: {e}")).flatten() {
                let path = entry.path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    stack.push(path);
                } else if (name.ends_with(".ts") || name.ends_with(".tsx")) && !name.contains(".test") && !name.contains("testSupport") && !name.contains("test-support") {
                    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path:?}: {e}"));
                    for command in invoked_names(&src) {
                        invoked += 1;
                        if !registered.contains(&command) {
                            missing.push(format!("{command} (in {name})"));
                        }
                    }
                }
            }
        }
        assert!(invoked > 100, "page scan: too few invocations, the scan broke: {invoked}");
        assert!(missing.is_empty(), "the page invokes commands the app does not register:\n  {}", missing.join("\n  "));
    }

    // ── The wiring pin ──────────────────────────────────────────────
    //
    // The composition root is the one seam NO layer test reaches: cargo
    // tests call command fns directly (State resolution never runs) and
    // the TS suites mock the ipc boundary. A1 was exactly this —
    // `manage(ArtifactsStore)` while every command waited on
    // `State<ArtifactsState>` — runtime-dead, silently disarming every
    // agent's skills on every spawn, invisible to both suites
    // (learning/state-signature-reviews-include-manage-inventory).
    //
    // The pin scans OUR OWN SOURCE as text: every `State<T>` parameter
    // anywhere under src/ must name a type the app manages. It fails
    // loud on surprises (a parse that finds nothing is a failure, not a
    // pass), so new syntax degrades into noise, never silence.
    //
    // Over-matching every fn signature — not just #[tauri::command] —
    // is deliberate: the safe direction. A non-command `State<T>` is
    // either managed (fine) or dead code the pin surfaces for free.

    /// Types managed NOT as a `Type::new()` literal in the builder
    /// chain but through a let binding in `setup` — the scan cannot
    /// resolve those; each entry names its start-injected type.
    /// KISS: explicit and reviewed beats binding resolution machinery.
    const SETUP_MANAGED_TYPES: &[&str] = &[
        // `let bridge = bridge::start(app.handle())?; app.manage(bridge);`
        "Bridge",
        // `app.manage(skills::GateRegistry::new(...));`
        "GateRegistry",
        "Discussions",
        "GitOperations",
        "FilePreviews",
        // `let lifecycle = … Lifecycle::start(doors, home) …; app.manage(lifecycle);`
        "Lifecycle",
        // `let sessions = … SessionMachine::start(waits.stop_grace) …; app.manage(sessions);`
        "SessionMachine",
        // `let core = terminal_core::TerminalCore::new(sessions.clone(), …); … app.manage(core);`
        "TerminalCore",
        // `let gate = forgotten::Gate::new(forgetting); … app.manage(gate);`
        "Gate",
        // `let tasks = … tasks::TasksState::start(tasks_gate, states) …; app.manage(tasks);`
        "TasksState",
        // `let roles = … roles::RolesState::start() …; app.manage(roles);`
        "RolesState",
        // `let limits = … limits::LimitsState::start() …; app.manage(limits);`
        "LimitsState",
        // `let model_catalogs = … ModelCatalogs::start() …; app.manage(model_catalogs);`
        "ModelCatalogs",
        // `let usage = … usage::UsageState::start(prices) …; app.manage(usage);`
        "UsageState",
        // `arrangement::start(app)?`: `app.manage(… Arrangement::start_at(&home, reference()) …)`
        "Arrangement",
        // `window_frame::start(app, …)?`: `app.manage(machine)` of `WindowFrame::start_at(&home, …)`
        "WindowFrame",
    ];

    /// The final path segment of a type expression: `crate::artifacts::
    /// ArtifactsState` → `ArtifactsState`; bare names pass through.
    fn final_segment(ty: &str) -> &str {
        ty.rsplit("::").next().unwrap_or(ty)
    }

    /// Every type expression appearing in a `State<...>` parameter in
    /// `src`, both spellings (`State<'_, T>` and `State<T>`),
    /// multiline-safe (signatures wrap across lines).
    fn state_params(src: &str) -> Vec<String> {
        let mut found = Vec::new();
        let bytes = src.as_bytes();
        let mut i = 0;
        while let Some(rel) = src[i..].find("State<") {
            let start = i + rel;
            // Skip string-ish false positives the cheap way: none exist
            // in the sources (no `State<` inside literals today); the
            // loud-failure rule below catches drift into one.
            let mut depth = 0usize;
            let mut j = start + "State".len();
            let mut inner = String::new();
            let mut closed = false;
            while j < bytes.len() {
                match bytes[j] {
                    b'<' => {
                        depth += 1;
                        if depth == 1 {
                            j += 1;
                            continue;
                        }
                    }
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            closed = true;
                            break;
                        }
                    }
                    _ => {}
                }
                if depth >= 1 {
                    inner.push(bytes[j] as char);
                }
                j += 1;
            }
            assert!(
                closed,
                "wiring pin: unbalanced State<…> — new syntax? fail loud, not silent"
            );
            // `<'_, T>` → strip the lifetime to `T`; `State<crate::x::T>`
            // keeps its path for final_segment() to normalize.
            let inner = inner.trim();
            let ty = inner
                .strip_prefix("'_, ")
                .or_else(|| inner.strip_prefix("'_ ,"))
                .unwrap_or(inner)
                .trim();
            if !ty.is_empty() && !ty.starts_with('\'') {
                found.push(ty.to_string());
            }
            i = start + "State".len();
        }
        found
    }

    /// Production source with `#[cfg(test)] mod … { … }` blocks removed:
    /// tests quote the hunted syntax itself, and State resolution is a
    /// production property. Brace-matched (strings containing braces
    /// would fool it — none do in test-mod headers; loud failures
    /// guard the edges).
    fn strip_test_mods(src: &str) -> String {
        let mut out = String::with_capacity(src.len());
        let mut rest = src;
        while let Some(rel) = rest.find("#[cfg(test)]") {
            let cut = rel + "#[cfg(test)]".len();
            out.push_str(&rest[..cut]);
            rest = &rest[cut..];
            // Skip attributes/comments to the `mod` keyword.
            if let Some(mod_rel) = rest.find("mod ") {
                let header_end = mod_rel + "mod ".len();
                out.push_str(&rest[..header_end]);
                rest = &rest[header_end..];
                // The mod name, then the brace-opened body.
                if let Some(brace) = rest.find('{') {
                    let name = &rest[..brace];
                    if name.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
                        .trim()
                        .is_empty()
                    {
                        out.push_str(&rest[..=brace]);
                        rest = &rest[brace + 1..];
                        let mut depth = 1usize;
                        let mut k = 0;
                        while k < rest.len() && depth > 0 {
                            match rest.as_bytes()[k] {
                                b'{' => depth += 1,
                                b'}' => depth -= 1,
                                _ => {}
                            }
                            k += 1;
                        }
                        out.push_str("/* tests stripped */}");
                        rest = &rest[k..];
                        continue;
                    }
                }
            }
            // Not a mod-block shape (e.g. an attribute on a fn): keep
            // scanning from after the attribute, cutting nothing.
            out.push_str(rest);
            break;
        }
        out.push_str(rest);
        out
    }

    /// SOURCE-TREE ABSENCE: this walks only `src/**/*.rs`; it does not claim
    /// to inspect every file under `src-tauri` or code outside the tree. No
    /// source in this scanned tree may set or remove KEEPDECK_HOME. Test homes
    /// are a fresh tmp dir per test by construction (paths.rs); the env
    /// override is a production mechanism nobody mutates. This scan — the
    /// wiring-pin pattern — makes an in-tree setter unreachable, which is what
    /// keeps the keepdeck_home() tripwire's blast radius fair: every trip
    /// source that can actually reach it (a shell export, out-of-tree
    /// mutation) reports honest process state and deserves its red.
    #[test]
    fn nothing_sets_or_removes_keepdeck_home() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders: Vec<String> = Vec::new();
        let mut stack = vec![src_dir.clone()];
        let mut scanned = 0usize;
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir)
                .unwrap_or_else(|e| panic!("home pin: reading {dir:?}: {e}"));
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    scanned += 1;
                    let src = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("home pin: reading {path:?}: {e}"));
                    // The matcher is intentionally same-line and literal: a
                    // cheap source pin, not a Rust parser. A direct negative
                    // setter test cannot live here because this scan reads
                    // its own source and would report that test as a finding.
                    for (idx, line) in src.lines().enumerate() {
                        // Kept on separate lines: this file is scanned
                        // too, and one line naming both would be a finding.
                        if (line.contains("env::set_var")
                            || line.contains("env::remove_var"))
                            && line.contains("KEEPDECK_HOME")
                        {
                            offenders.push(format!(
                                "{}:{}: {}",
                                path.file_name().unwrap().to_string_lossy(),
                                idx + 1,
                                line.trim()
                            ));
                        }
                    }
                }
            }
        }
        assert!(scanned > 50, "home pin: scanned too few files — the walk broke, fail loud");
        assert!(
            offenders.is_empty(),
            "KEEPDECK_HOME must never be set or removed in-tree: test homes \
             are a fresh tmp dir per test by construction (paths.rs). To \
             change the home, change paths.rs, not the env.\n  {}",
            offenders.join("\n  ")
        );
    }

    #[test]
    fn every_state_param_is_managed() {
        let lib_src = include_str!("lib.rs");

        // The managed set: builder-chain `.manage(Type…)` literals +
        // the setup allowlist.
        let mut managed: Vec<String> = Vec::new();
        for line in lib_src.lines() {
            if let Some(rest) = line.trim().strip_prefix(".manage(") {
                let arg = rest.trim_end_matches(')').trim();
                // `Type::new()` / `Type::default()` / `Type::name(args)`:
                // the type is everything before the final `::`.
                if let Some(pos) = arg.rfind("::") {
                    managed.push(final_segment(&arg[..pos]).to_string());
                } else {
                    panic!(
                        "wiring pin: .manage({arg}) is not a Type::… literal — \
                         add it to SETUP_MANAGED_TYPES or teach the scan"
                    );
                }
            }
        }
        managed.extend(SETUP_MANAGED_TYPES.iter().map(|s| s.to_string()));
        assert!(
            !managed.is_empty(),
            "wiring pin: no .manage( lines found — scan broke, fail loud"
        );

        // The consumer set: every State<T> across src/**.rs.
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut consumers: Vec<(String, String)> = Vec::new(); // (type, file)
        let mut stack = vec![src_dir.clone()];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir)
                .unwrap_or_else(|e| panic!("wiring pin: reading {dir:?}: {e}"));
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let src = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("wiring pin: reading {path:?}: {e}"));
                    // Production code only: test modules quote the very
                    // syntax this pin hunts (this test's own body
                    // included), and State resolution is a runtime
                    // property of production signatures.
                    let prod = strip_test_mods(&src);
                    for ty in state_params(&prod) {
                        consumers.push((
                            final_segment(&ty).to_string(),
                            path.file_name().unwrap().to_string_lossy().into_owned(),
                        ));
                    }
                }
            }
        }
        assert!(
            !consumers.is_empty(),
            "wiring pin: no State<…> params found — scan broke, fail loud"
        );

        let mut unmanaged: Vec<String> = consumers
            .iter()
            .filter(|(ty, _)| !managed.contains(ty))
            .map(|(ty, file)| format!("{ty} (in {file})"))
            .collect();
        if !unmanaged.is_empty() {
            unmanaged.sort();
            panic!(
                "wiring pin: State<…> of unmanaged types — the A1 class. \
                 Manage them in lib.rs or fix the signature:\n  {}",
                unmanaged.join("\n  ")
            );
        }
    }
}
