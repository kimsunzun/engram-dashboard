use std::future::Future;
use std::sync::atomic::Ordering;

use super::testing::FakeHost;
use super::*;
use crate::state::landing::MonitorArea;

// ── The ledger ──

struct World {
    host: Arc<FakeHost>,
    windows: LightWindows,
}

fn world() -> World {
    let host = Arc::new(FakeHost::default());
    World {
        windows: LightWindows::new(Arc::clone(&host) as Arc<dyn LightWindowHost>),
        host,
    }
}

fn key(agent: &str) -> LightWindowKey {
    LightWindowKey::LaunchBlocked(agent.into())
}

fn person_in(window: &str) -> Asker {
    Asker {
        window: Some(window.into()),
        anchor: None,
        focus: true,
    }
}

fn run<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

impl World {
    fn show(&self, agent: &str, asker: &Asker) -> Result<LightShown, String> {
        run(async {
            self.windows
                .turn(key(agent))
                .await
                .show("name", asker)
                .await
                .map(|show| show.shown)
        })
    }

    fn opened(&self) -> Vec<OpenLightWindow> {
        sync::lock(&self.host.opened).clone()
    }

    fn last_label(&self) -> String {
        self.opened().last().unwrap().label.clone()
    }

    fn destroyed(&self) -> Vec<String> {
        sync::lock(&self.host.destroyed).clone()
    }

    fn closing(&self, label: &str) -> Option<u64> {
        self.windows
            .view_of(label)
            .unwrap()
            .closing
            .map(|ask| ask.ask)
    }
}

// ADR-0302 decision 9: the run marker keeps a label of an earlier run from naming a window of this one.
#[test]
fn a_label_carries_the_run_marker_and_the_view_names_the_kind() {
    let w = world();
    assert_eq!(w.show("a", &person_in("main")), Ok(LightShown::Opened));
    let label = w.last_label();
    assert!(is_light_label(&label));
    assert_eq!(label, format!("light-{}-1", run_marker()));
    let view = w.windows.view_of(&label).unwrap();
    assert_eq!(
        (view.key, view.name.as_str(), view.closing),
        (key("a"), "name", None)
    );
    assert_eq!(w.windows.view_of("light-00000000-1"), None);
}

// The page compares these words (`LightWindowPage.tsx`).
#[test]
fn the_view_goes_to_the_page_as_a_kind_and_its_agent() {
    let view = LightWindowView {
        key: key("a"),
        name: "reviewer".into(),
        closing: Some(CloseAsk { ask: 3 }),
        activated: true,
    };
    assert_eq!(
        serde_json::to_value(view).unwrap(),
        serde_json::json!({ "key": { "kind": "launch-blocked", "agent": "a" }, "name": "reviewer", "closing": { "ask": 3 }, "activated": true })
    );
}

// ── The focus a page reads when it loads (ADR-0599) ──

const ON_SCREEN: OsWindowState = OsWindowState {
    visible: true,
    minimized: false,
    maximized: false,
    fullscreen: false,
    focused: false,
    awaiting_first_paint: false,
};
const IN_FRONT: OsWindowState = OsWindowState {
    focused: true,
    ..ON_SCREEN
};

fn both_kinds() -> [LightWindowKey; 2] {
    [
        LightWindowKey::LaunchBlocked("a".into()),
        LightWindowKey::AgentPresets("a".into()),
    ]
}

impl World {
    fn show_key(&self, key: LightWindowKey, asker: &Asker) -> String {
        run(async {
            let turn = self.windows.turn(key).await;
            turn.show("name", asker).await.unwrap().window
        })
    }

    /// What a page loaded now reads while its OS window is `state`.
    fn activated_as(&self, label: &str, state: OsWindowState) -> bool {
        sync::lock(&self.host.states).insert(label.to_owned(), state);
        self.activated(label)
    }

    fn activated(&self, label: &str) -> bool {
        self.windows.view_of(label).unwrap().activated
    }
}

// T-401: Windows gives the window the focus, takes it and gives it again while it is built, and its first show comes without an event.
#[test]
fn a_page_loaded_while_its_window_is_built_reads_how_it_will_be_shown() {
    for key in both_kinds() {
        for person in [true, false] {
            let host = Arc::new(FakeHost::default());
            let windows = Arc::new(LightWindows::new(
                Arc::clone(&host) as Arc<dyn LightWindowHost>
            ));
            let read = Arc::new(Mutex::new(Vec::new()));
            *sync::lock(&host.while_building) = Some(Box::new({
                let (host, windows, read) =
                    (Arc::clone(&host), Arc::clone(&windows), Arc::clone(&read));
                move |label| {
                    for focused in [true, false, true, false] {
                        let hidden = OsWindowState {
                            focused,
                            ..OsWindowState::default()
                        };
                        sync::lock(&host.states).insert(label.to_owned(), hidden);
                        sync::lock(&read).push(windows.view_of(label).unwrap().activated);
                    }
                }
            }));
            let asker = Asker {
                focus: person,
                ..Asker::default()
            };
            let label = run(async {
                let turn = windows.turn(key.clone()).await;
                turn.show("name", &asker).await.unwrap().window
            });
            assert_eq!(*sync::lock(&read), [person; 4], "{key:?}");
            assert_eq!(
                windows.view_of(&label).unwrap().activated,
                person,
                "{key:?}: built, waiting for its first paint"
            );
        }
    }
}

#[test]
fn a_page_loaded_again_after_the_first_show_reads_the_focus_its_window_has() {
    for key in both_kinds() {
        for asker in [person_in("main"), Asker::default()] {
            let w = world();
            let label = w.show_key(key.clone(), &asker);
            for (state, activated, what) in [
                (IN_FRONT, true, "in front"),
                (ON_SCREEN, false, "behind"),
                (IN_FRONT, true, "in front again"),
                (OsWindowState::default(), false, "hidden with its owner"),
            ] {
                assert_eq!(
                    w.activated_as(&label, state),
                    activated,
                    "{key:?} {asker:?}: {what}"
                );
            }
        }
    }
}

#[test]
fn a_window_asked_for_again_before_its_first_show_takes_the_focus_once_a_person_asked() {
    for key in both_kinds() {
        let w = world();
        let label = w.show_key(key.clone(), &Asker::default());
        assert!(!w.activated(&label));
        w.show_key(key.clone(), &Asker::default());
        assert!(!w.activated(&label));
        w.show_key(key.clone(), &person_in("main"));
        assert!(w.activated(&label));
        w.show_key(key, &Asker::default());
        assert!(w.activated(&label), "the person's request stands");
    }
}

// Windows can refuse the foreground.
#[test]
fn a_shown_window_asked_for_again_reads_the_focus_it_got_not_the_one_asked_for() {
    for key in both_kinds() {
        let w = world();
        let label = w.show_key(key.clone(), &Asker::default());
        sync::lock(&w.host.states).insert(label.clone(), ON_SCREEN);
        w.show_key(key, &person_in("main"));
        assert!(!w.activated(&label), "refused");
        assert!(w.activated_as(&label, IN_FRONT), "granted");
    }
}

// ADR-0591 decision 6
#[test]
fn a_window_is_owned_by_the_tab_window_it_was_asked_in_and_a_light_window_passes_its_owner_and_zoom_on(
) {
    let w = world();
    sync::lock(&w.host.zooms).extend([("main".to_owned(), 1), ("slot-popup-3".to_owned(), -2)]);
    w.show("a", &person_in("slot-popup-3")).unwrap();
    let light = w.last_label();
    w.show("b", &person_in(&light)).unwrap();
    w.show("c", &Asker::default()).unwrap();
    // A light window that went meanwhile.
    w.show("d", &person_in("light-gone-1")).unwrap();
    let owners: Vec<(String, i8)> = w
        .opened()
        .into_iter()
        .map(|request| (request.owner, request.zoom_level))
        .collect();
    let expected = [
        ("slot-popup-3", -2),
        ("slot-popup-3", -2),
        ("main", 1),
        ("main", 1),
    ];
    assert_eq!(
        owners,
        expected.map(|(owner, zoom)| (owner.to_owned(), zoom))
    );
    let zoom_of = |window: &str| w.windows.zoom_level(window);
    assert_eq!(
        [zoom_of(&light), zoom_of("slot-popup-3"), zoom_of("main")],
        [-2, -2, 1]
    );
}

#[test]
fn an_open_window_is_brought_forward_and_keeps_its_owner_whoever_asks() {
    let w = world();
    w.show("a", &person_in("slot-popup-3")).unwrap();
    let label = w.last_label();
    sync::lock(&w.host.states).insert("slot-popup-3".into(), OsWindowState::default());
    assert_eq!(w.show("a", &person_in("main")), Ok(LightShown::Reused));
    assert_eq!(w.opened().len(), 1);
    assert_eq!(*sync::lock(&w.host.raised), [(label, true)]);
    assert_eq!(
        *sync::lock(&w.host.shows),
        ["open", "owner slot-popup-3", "raise"],
        "its own owner is brought back, not the window that asks now"
    );
}

// ADR-0591 decision 6
#[test]
fn a_minimized_or_hidden_owner_is_brought_back_before_the_window() {
    let shown = OsWindowState {
        visible: true,
        ..OsWindowState::default()
    };
    let cases = [
        (
            "minimized",
            OsWindowState {
                minimized: true,
                ..shown
            },
            true,
        ),
        ("hidden", OsWindowState::default(), true),
        ("on screen", shown, false),
        // The first paint shows it.
        (
            "not painted yet",
            OsWindowState {
                awaiting_first_paint: true,
                ..OsWindowState::default()
            },
            false,
        ),
    ];
    for (what, state, brought) in cases {
        let w = world();
        sync::lock(&w.host.states).insert("main".into(), state);
        w.show("a", &Asker::default()).unwrap();
        w.show("a", &Asker::default()).unwrap();
        let expected: &[&str] = if brought {
            &["owner main", "open", "owner main", "raise"]
        } else {
            &["open", "raise"]
        };
        assert_eq!(*sync::lock(&w.host.shows), expected, "{what}");
        assert_eq!(
            sync::lock(&w.host.raised)[0].1,
            false,
            "{what}: an LLM's request takes no foreground"
        );
    }
}

#[test]
fn a_failed_build_is_the_answer_and_leaves_no_entry() {
    let w = world();
    w.host.fail_open.store(true, Ordering::SeqCst);
    assert_eq!(w.show("a", &Asker::default()), Err("build failed".into()));
    run(async { assert_eq!(w.windows.turn(key("a")).await.label(), None) });
    w.host.fail_open.store(false, Ordering::SeqCst);
    assert_eq!(w.show("a", &Asker::default()), Ok(LightShown::Opened));
}

#[test]
fn a_window_found_gone_is_replaced_under_a_new_label() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let first = w.last_label();
    w.host.gone_on_raise.store(true, Ordering::SeqCst);
    assert_eq!(w.show("a", &Asker::default()), Ok(LightShown::Opened));
    assert_ne!(w.last_label(), first);
    assert_eq!(w.windows.view_of(&first), None);
    // A late `Destroyed` of the first takes nothing from the second.
    w.windows.forget(&first);
    assert!(w.windows.view_of(&w.last_label()).is_some());
}

// ADR-0591 decision 7
#[test]
fn a_close_asks_the_page_and_the_window_stays_until_it_settles() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let label = w.last_label();
    assert_eq!(w.windows.request_close(&label), CloseRequest::Asked);
    let ask = w.closing(&label).unwrap();
    assert_eq!(
        *sync::lock(&w.host.asked_close),
        [(label.clone(), CloseAsk { ask })]
    );
    assert!(w.destroyed().is_empty());

    w.windows.settle_close(&label, ask, true);
    assert_eq!(w.destroyed(), [label.clone()]);
    assert_eq!(w.windows.view_of(&label), None);
    assert_eq!(w.windows.request_close(&label), CloseRequest::Unknown);
}

#[test]
fn a_page_whose_edit_failed_stays_open_and_the_next_close_asks_it_again() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let label = w.last_label();
    w.windows.request_close(&label);
    let first = w.closing(&label).unwrap();
    w.windows.settle_close(&label, first, false);
    assert_eq!(w.closing(&label), None);
    assert!(w.destroyed().is_empty());

    assert_eq!(w.windows.request_close(&label), CloseRequest::Asked);
    w.windows.settle_close(&label, first, true);
    assert!(
        w.destroyed().is_empty(),
        "an answer to the earlier request settles nothing"
    );
}

#[test]
fn a_second_close_destroys_without_waiting_for_the_page() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let label = w.last_label();
    assert_eq!(w.windows.request_close(&label), CloseRequest::Asked);
    assert_eq!(w.windows.request_close(&label), CloseRequest::Destroyed);
    assert_eq!(sync::lock(&w.host.asked_close).len(), 1);
    assert_eq!(w.destroyed(), [label.clone()]);
    assert_eq!(w.windows.view_of(&label), None);
    assert_eq!(w.show("a", &Asker::default()), Ok(LightShown::Opened));
}

#[test]
fn a_show_ends_the_close_and_the_pages_late_answer_is_refused() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let label = w.last_label();
    w.windows.request_close(&label);
    let ask = w.closing(&label).unwrap();

    assert_eq!(w.show("a", &Asker::default()), Ok(LightShown::Reused));
    assert_eq!(w.opened().len(), 1, "no second window of the key");
    assert_eq!(w.closing(&label), None);

    w.windows.settle_close(&label, ask, true);
    assert!(w.destroyed().is_empty());
    assert!(w.windows.view_of(&label).is_some());
}

// ADR-0497 decision 2: the entry leaves in the step that destroys, so a show before that step keeps the window.
#[test]
fn a_show_before_a_posted_destroy_runs_keeps_the_window() {
    let w = world();
    w.show("a", &Asker::default()).unwrap();
    let label = w.last_label();
    w.windows.request_close(&label);
    w.host.hold_destroys.store(true, Ordering::SeqCst);
    assert_eq!(w.windows.request_close(&label), CloseRequest::Destroyed);
    assert_eq!(w.show("a", &Asker::default()), Ok(LightShown::Reused));
    w.host.run_destroys();
    assert!(w.destroyed().is_empty());
    assert!(w.windows.view_of(&label).is_some());
}

#[test]
fn the_list_names_each_window_its_owner_and_its_kind_in_the_order_they_opened() {
    let w = world();
    for n in 1..=10 {
        w.show(&format!("a{n}"), &person_in("slot-popup-1"))
            .unwrap();
    }
    w.show("a1", &person_in("main")).unwrap();
    let listed = w.windows.list();
    let opened: Vec<String> = w.opened().into_iter().map(|o| o.label).collect();
    assert_eq!(
        listed.iter().map(|l| l.window.clone()).collect::<Vec<_>>(),
        opened
    );
    assert_eq!(
        listed[0],
        ListedLightWindow {
            window: opened[0].clone(),
            key: key("a1"),
            owner: "slot-popup-1".into()
        }
    );
}

// ADR-0591 decision 7: a command gets one answer, and a second request would drop the edits the page waits for.
#[tokio::test(start_paused = true)]
async fn a_commands_close_answers_closed_once_the_window_went_and_closing_when_the_page_still_waits(
) {
    let w = world();
    assert_eq!(
        w.windows.close("light-00000000-1").await,
        CommandClose::Unknown
    );
    for agent in ["quick", "slow"] {
        let turn = w.windows.turn(key(agent)).await;
        turn.show("name", &Asker::default()).await.unwrap();
    }
    let labels: Vec<String> = w.opened().into_iter().map(|o| o.label).collect();

    let page = async {
        while w.closing(&labels[0]).is_none() {
            tokio::task::yield_now().await;
        }
        let ask = w.closing(&labels[0]).unwrap();
        w.windows.settle_close(&labels[0], ask, true);
    };
    let started = tokio::time::Instant::now();
    let (answer, ()) = tokio::join!(w.windows.close(&labels[0]), page);
    assert_eq!(answer, CommandClose::Closed);
    assert_eq!(started.elapsed(), Duration::ZERO, "no wait once it went");

    assert_eq!(w.windows.close(&labels[1]).await, CommandClose::Closing);
    assert_eq!(started.elapsed(), CLOSE_WAIT);
    assert_eq!(w.destroyed(), [labels[0].clone()], "it was only asked");
    assert_eq!(w.windows.close(&labels[1]).await, CommandClose::Closed);
    assert_eq!(w.destroyed(), labels);
}

// ── Placement ──

fn area(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorArea {
    MonitorArea { x, y, w, h, scale }
}

/// A monitor without a taskbar.
fn bare(x: i32, y: i32, w: u32, h: u32, scale: f64) -> Display {
    let monitor = area(x, y, w, h, scale);
    Display {
        monitor,
        work: monitor,
    }
}

fn screen() -> Display {
    bare(0, 0, 1920, 1080, 1.0)
}

/// The first display is the primary one.
fn desk(displays: impl Into<Vec<Display>>) -> Desk {
    Desk {
        displays: displays.into(),
        ..Desk::default()
    }
}

const FRAME: ClientFrame = ClientFrame {
    x: 100,
    y: 50,
    w: 1200,
    h: 800,
    scale: 1.0,
};
const SIZE: WindowSize = WindowSize::Narrow;

fn row_at(x: f64, y: f64, w: f64) -> BlockAnchor {
    BlockAnchor { x, y, w, h: 24.0 }
}

fn place(
    anchor: Option<BlockAnchor>,
    frame: Option<ClientFrame>,
    desk: &Desk,
) -> Option<(i32, i32)> {
    place_light_window(anchor, frame, desk, SIZE, 0).map(|at| (at.x, at.y))
}

#[test]
fn an_anchored_window_sits_right_of_the_row_top_aligned() {
    let at = place(
        Some(row_at(0.0, 200.0, 250.0)),
        Some(FRAME),
        &desk([screen()]),
    );
    assert_eq!(at, Some((100 + 250 + 4, 50 + 200)));
}

#[test]
fn an_anchored_window_with_no_room_on_the_right_goes_left_of_the_row() {
    let frame = ClientFrame {
        x: 1000,
        w: 800,
        ..FRAME
    };
    let at = place(
        Some(row_at(500.0, 0.0, 200.0)),
        Some(frame),
        &desk([screen()]),
    );
    assert_eq!(at, Some((1000 + 500 - 4 - 420, 50)));
}

// A row ending at the monitor's right edge: the monitor is the row's own, so the window flips left and stays on screen.
#[test]
fn a_row_ending_at_the_monitors_right_edge_flips_the_window_left_on_that_monitor() {
    let frame = ClientFrame {
        x: 0,
        y: 0,
        w: 1920,
        h: 1040,
        scale: 1.0,
    };
    let at = place(
        Some(row_at(1700.0, 300.0, 218.0)),
        Some(frame),
        &desk([screen()]),
    );
    assert_eq!(at, Some((1700 - 4 - 420, 300)));
}

// ADR-0591 decision 3
#[test]
fn with_room_on_neither_side_the_window_goes_over_the_middle_of_the_window_that_asked() {
    let frame = ClientFrame {
        x: 100,
        y: 100,
        w: 700,
        h: 800,
        scale: 1.0,
    };
    let narrow = bare(0, 0, 900, 1080, 1.0);
    let at = place(
        Some(row_at(200.0, 40.0, 400.0)),
        Some(frame),
        &desk([narrow]),
    );
    assert_eq!(at, Some((100 + (700 - 420) / 2, 100 + 126)), "45 % of 280");
}

#[test]
fn the_taskbar_is_left_out_of_the_room_and_of_the_middle() {
    // A taskbar 48 high at the bottom, then one 60 wide at the right.
    let bottom = Display {
        work: area(0, 0, 1920, 1032, 1.0),
        ..screen()
    };
    let frame = ClientFrame {
        h: 1000,
        y: 0,
        ..FRAME
    };
    let at = place(
        Some(row_at(0.0, 900.0, 250.0)),
        Some(frame),
        &desk([bottom]),
    );
    assert_eq!(at, Some((354, 1032 - 520)));
    assert_eq!(
        place(None, None, &desk([bottom])),
        Some(((1920 - 420) / 2, 230)),
        "45 % of 512"
    );

    let right = Display {
        work: area(0, 0, 1860, 1080, 1.0),
        ..screen()
    };
    // It would fit in the monitor, by 1896, but not beside the taskbar.
    let at = place(
        Some(row_at(1200.0, 100.0, 172.0)),
        Some(FRAME),
        &desk([right]),
    );
    assert_eq!(at, Some((1300 - 4 - 420, 150)));
}

#[test]
fn without_an_anchor_the_window_goes_over_the_middle_of_the_frame() {
    let at = place(None, Some(FRAME), &desk([screen()]));
    assert_eq!(at, Some((100 + 600 - 210, 50 + 126)), "45 % of 280");
}

// ADR-0591
#[test]
fn the_size_grows_with_the_zoom_and_decides_the_side_with_it() {
    let row = Some(row_at(500.0, 0.0, 200.0));
    let at = |zoom| {
        place_light_window(
            row,
            Some(FRAME),
            &desk([bare(0, 0, 1300, 1080, 1.0)]),
            SIZE,
            zoom,
        )
        .unwrap()
    };
    let normal = at(0);
    assert_eq!((normal.x, normal.w, normal.h), (804, 420.0, 520.0));
    let larger = at(1);
    assert_eq!((larger.w, larger.h), (504.0, 624.0));
    assert_eq!(larger.x, 600 - 4 - 504, "no room on the right at 120 %");
}

#[test]
fn a_window_larger_than_the_work_area_is_cut_to_it() {
    let small = Display {
        monitor: area(0, 0, 800, 600, 2.0),
        work: area(0, 0, 800, 560, 2.0),
    };
    let frame = ClientFrame {
        x: 0,
        y: 0,
        w: 800,
        h: 560,
        scale: 2.0,
    };
    let at = place_light_window(
        Some(row_at(0.0, 100.0, 100.0)),
        Some(frame),
        &desk([small]),
        SIZE,
        0,
    )
    .unwrap();
    assert_eq!((at.x, at.y, at.w, at.h), (0, 0, 400.0, 280.0));
}

// DPI: the anchor is unfolded with the frame's scale, the window is sized with the scale of the monitor it lands on.
#[test]
fn the_anchor_uses_the_frames_scale_and_the_size_the_landing_monitors() {
    let frame = ClientFrame {
        scale: 1.5,
        ..FRAME
    };
    let screens = [bare(0, 0, 1920, 1080, 1.5), bare(1920, 0, 1920, 1080, 1.0)];
    let at = place(Some(row_at(0.0, 100.0, 200.0)), Some(frame), &desk(screens));
    assert_eq!(at, Some((100 + 306, 50 + 150)));

    let frame = ClientFrame {
        scale: 2.0,
        ..FRAME
    };
    let (_, y) = place(
        Some(row_at(0.0, 950.0, 200.0)),
        Some(frame),
        &desk([bare(0, 0, 3840, 2160, 2.0)]),
    )
    .unwrap();
    assert_eq!(y, 2160 - 1040);
}

// A minimized window reads about (-32000, -32000) and 0×0: treated as no frame — the middle of the primary monitor, on screen.
#[test]
fn a_minimized_or_unseen_frame_puts_the_window_in_the_middle_of_the_primary_monitor() {
    let primary = bare(1920, 0, 2560, 1440, 1.0);
    let screens = Desk {
        primary: 1,
        ..desk([screen(), primary])
    };
    let middle = Some((1920 + (2560 - 420) / 2, 414));
    let minimized = ClientFrame {
        x: -32000,
        y: -32000,
        w: 0,
        h: 0,
        scale: 1.0,
    };
    let anchor = Some(row_at(10.0, 10.0, 100.0));
    assert_eq!(place(anchor, Some(minimized), &screens), middle);
    let unseen = ClientFrame {
        x: -32000,
        y: -32000,
        ..FRAME
    };
    assert_eq!(place(None, Some(unseen), &screens), middle);
    assert_eq!(place(anchor, Some(unseen), &screens), middle);
    assert_eq!(place(None, None, &screens), middle);
    // No primary known reads as the first one (`placement::desk`).
    assert_eq!(
        place(None, None, &desk([screen(), primary])),
        Some(((1920 - 420) / 2, 252))
    );
    assert_eq!(place(None, None, &Desk::default()), None);
}

/// A window on the second monitor that hangs off its right edge: its middle, at 4000, is on no monitor.
const HANGING: ClientFrame = ClientFrame {
    x: 3000,
    w: 2000,
    ..FRAME
};

fn two_screens() -> Desk {
    desk([screen(), bare(1920, 0, 1920, 1080, 1.0)])
}

#[test]
fn a_row_in_sight_places_the_window_beside_it_though_the_middle_of_its_window_is_off_every_screen()
{
    let at = place(
        Some(row_at(0.0, 100.0, 250.0)),
        Some(HANGING),
        &two_screens(),
    );
    assert_eq!(at, Some((3000 + 250 + 4, 50 + 100)));
}

// The reference graph's window: what is kept free is the whole window that asked.
#[test]
fn a_whole_window_that_hangs_off_the_screen_counts_by_the_part_in_sight() {
    let whole = |frame: ClientFrame| BlockAnchor {
        x: 0.0,
        y: 0.0,
        w: f64::from(frame.w),
        h: f64::from(frame.h),
    };
    let at = |frame| {
        place_light_window(
            Some(whole(frame)),
            Some(frame),
            &two_screens(),
            WindowSize::Large,
            0,
        )
        .map(|at| (at.x, at.y))
    };
    assert_eq!(at(HANGING), Some((3000 - 4 - 970, 50)));
    // Off the left edge of the first one, its middle at -200.
    let left = ClientFrame {
        x: -1200,
        w: 2000,
        ..FRAME
    };
    assert_eq!(at(left), Some((800 + 4, 50)));
}

#[test]
fn a_frame_partly_off_the_screen_keeps_the_window_on_the_monitor_that_shows_it() {
    let at = place(None, Some(HANGING), &two_screens());
    assert_eq!(at, Some((3840 - 420, 50 + 126)));
}

#[test]
fn a_row_out_of_sight_leaves_the_choice_to_the_frame() {
    let at = place(
        Some(row_at(1500.0, 100.0, 250.0)),
        Some(HANGING),
        &two_screens(),
    );
    assert_eq!(at, Some((3840 - 420, 150)));
}

#[test]
fn a_huge_but_finite_anchor_is_clamped_into_the_monitor_of_its_window() {
    let at = place(
        Some(row_at(1.0e7, 1.0e7, 10.0)),
        Some(FRAME),
        &desk([screen()]),
    );
    assert_eq!(at, Some((1920 - 420, 1080 - 520)));
    let frame = ClientFrame {
        x: 0,
        y: 10,
        w: 100,
        h: 100,
        scale: 1.0,
    };
    assert_eq!(
        place(None, Some(frame), &desk([bare(0, 0, 1000, 1000, 1.0)])),
        Some((0, 0))
    );
}

// ── The OS title ──

fn titles(w: &World) -> Vec<(String, LightWindowKey, String)> {
    std::mem::take(&mut *sync::lock(&w.host.retitled))
}

fn renamed(w: &World, agent: &str, name: &str) {
    sync::lock(&w.host.layout.0).update_agent_names(&[(agent.into(), name.into())]);
}

#[test]
fn a_retitle_reaches_every_kind_and_the_new_name_stays_in_the_entry() {
    let w = world();
    let kinds = [
        LightWindowKey::LaunchBlocked("a".into()),
        LightWindowKey::AgentPresets("a".into()),
        LightWindowKey::AgentPresets("b".into()),
    ];
    let labels = kinds.clone().map(|kind| {
        run(async {
            let turn = w.windows.turn(kind).await;
            turn.show("old", &Asker::default()).await.unwrap().window
        })
    });
    titles(&w);
    renamed(&w, "a", "new");

    w.windows.retitle_all();
    let mut set = titles(&w);
    set.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    // The name ledger does not know "b": its window keeps the name it has.
    let names = ["new", "new", "old"];
    let expected: Vec<_> = labels
        .iter()
        .cloned()
        .zip(kinds)
        .zip(names)
        .map(|((label, kind), name)| (label, kind, name.to_owned()))
        .collect();
    assert_eq!(set, expected);
    for (label, name) in labels.iter().zip(names) {
        assert_eq!(w.windows.view_of(label).unwrap().name, name);
    }

    w.show("a", &person_in("main")).unwrap();
    assert_eq!(
        w.windows.view_of(&labels[0]).unwrap().name,
        "new",
        "a reuse brings no old name back"
    );
}

// The change ran before the window existed, so no retitle of its own could reach it.
#[test]
fn a_window_whose_agent_was_renamed_during_the_build_gets_the_new_name_after_it() {
    let w = world();
    renamed(&w, "a", "new");
    w.show("a", &person_in("main")).unwrap();
    let label = w.last_label();
    assert_eq!(
        w.opened()[0].name,
        "name",
        "built with what the caller read"
    );
    assert_eq!(titles(&w), [(label.clone(), key("a"), "new".to_owned())]);
    assert_eq!(w.windows.view_of(&label).unwrap().name, "new");
}

#[test]
fn a_window_that_went_gets_no_title() {
    let w = world();
    w.show("a", &person_in("main")).unwrap();
    titles(&w);
    w.windows.forget(&w.last_label());
    w.windows.retitle_all();
    assert_eq!(titles(&w), []);
}

#[test]
fn keeping_a_window_open_ends_its_close_and_shows_nothing() {
    let w = world();
    w.show("a", &person_in("main")).unwrap();
    let label = w.last_label();
    w.windows.request_close(&label);
    let shows = sync::lock(&w.host.shows).len();
    run(async {
        let turn = w.windows.turn(key("a")).await;
        assert_eq!(turn.keep_open(), Some(label.clone()));
        assert_eq!(w.closing(&label), None);
        assert_eq!(sync::lock(&w.host.shows).len(), shows);
        assert!(!turn.raise("light-00000000-9", true).await, "not open");
        assert_eq!(sync::lock(&w.host.shows).len(), shows);
        assert_eq!(
            w.windows.turn(key("b")).await.keep_open(),
            None,
            "its key has no window"
        );
    });
}
