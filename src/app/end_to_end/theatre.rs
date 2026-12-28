//! Theatre mode: its controls stay while the pointer is on them, and the
//! drawing tools come up beside the video.

use slint::platform::Key;

use super::*;

#[test]
fn theatre_controls_stay_under_the_pointer_and_drawing_tools_come_up() {
    run_apart("theatre::theatre", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 8, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 8, 660)
    });
}

#[test]
#[ignore = "run by theatre_controls_stay_under_the_pointer_and_drawing_tools_come_up"]
fn theatre() {
    play(|dir| async move { script(&dir).await });
}

/// Longer than the controls stay without the pointer.
const GONE: u64 = 1500;

async fn script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let n = app.ui.global::<NotesBridge>();
    a.set_sound_on(false);
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let (width, height) = (1200.0, 700.0);
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(width, height));
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 0, 199]);
    app.cut(1, "Bea", [0, 0, 199]);

    let send = |event| app.ui.window().dispatch_event(event);
    let to = |x: f32, y: f32| {
        let position = LogicalPosition::new(x, y);
        send(WindowEvent::PointerMoved { position });
    };
    // What cannot be seen is not found.
    let there = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app.ui, label)
            .next()
            .is_some()
    };
    let bar = || there("Forward one frame");
    // The whole bar, whatever lies on it, and its edges.
    let all_over = async |what: &str| {
        let top = app.place("Zoom the timeline in")[1] - 40.0;
        for y in [height - 1.0, height - 20.0, height - 40.0, top + 45.0, top] {
            for step in 0..=30 {
                to((width - 1.0) * step as f32 / 30.0, y);
                assert!(bar(), "{what}: {step} {y}");
                wait(2).await;
                assert!(bar(), "{what}: a moment later, {step} {y}");
            }
        }
    };

    for tab in [0, 1] {
        app.show_tab(tab);
        if tab == 1 {
            k.invoke_add_layer(0);
            k.invoke_add_layer(1);
            until("the picture", || k.get_frame().size().width > 0).await;
        }
        to(600.0, 200.0);
        a.invoke_toggle_theatre();
        wait(50).await;
        assert!(bar(), "found on entry");
        until("the controls gone", || !bar()).await;
        // Up again at the bottom edge, and there as long as the pointer is.
        to(600.0, height - 5.0);
        wait(20).await;
        all_over("theatre").await;
        for label in ["Forward one frame", "Play", "Zoom the timeline in"] {
            let (x, y) = middle(app.place(label));
            to(x, y);
            wait(GONE).await;
            assert!(bar(), "resting on {label}");
        }
        to(600.0, 200.0);
        wait(200).await;
        assert!(bar(), "not at once");
        wait(GONE).await;
        assert!(!bar());
        // Only the comparison has drawings of its own.
        to(600.0, height - 5.0);
        wait(20).await;
        assert_eq!(there("Draw"), tab == 1);
        assert_eq!(app.unnamed_controls(), [""; 0]);
        app.key(Key::Escape);
        wait(20).await;
        assert!(!a.get_theatre());
    }

    // An open menu holds the controls, wherever the pointer goes in it.
    a.invoke_toggle_theatre();
    wait(20).await;
    to(600.0, height - 5.0);
    wait(20).await;
    click(&app, "Loop playback");
    wait(20).await;
    to(600.0, 200.0);
    wait(GONE).await;
    assert!(bar(), "the menu is open");
    app.key(Key::Escape);
    wait(20).await;
    assert!(a.get_theatre() && bar(), "only the menu closed");
    to(601.0, 201.0);
    wait(GONE).await;
    assert!(!bar());

    // The button brings up the tools, and they stay without the controls.
    let tools = [
        "Line",
        "Point",
        "Arrow",
        "Pen",
        "Circle",
        "Angle",
        "Text",
        "Distance",
        "Drawing colour 1",
        "Drawing colour 4",
        "Show drawings",
        "Drawings on all clips",
        "Undo the last drawing",
        "Clear all drawings",
        "Close the drawing tools",
    ];
    assert!(!there("Line"));
    to(600.0, height - 5.0);
    wait(20).await;
    click(&app, "Draw");
    wait(20).await;
    to(600.0, 200.0);
    wait(GONE).await;
    assert!(!bar());
    for tool in tools {
        let [x, y, w, h] = app.place(tool);
        assert!(
            x >= width - 70.0 && x + w <= width - 10.0 && y >= 0.0 && y + h <= height,
            "{tool}"
        );
    }
    assert_eq!(app.unnamed_controls(), [""; 0]);
    let made = || app.project().annotations.len();
    for (at, (label, tool)) in [
        ("Line", TeleTool::Line),
        ("Arrow", TeleTool::Arrow),
        ("Pen", TeleTool::Freehand),
        ("Circle", TeleTool::Circle),
        ("Distance", TeleTool::Measure),
    ]
    .into_iter()
    .enumerate()
    {
        click(&app, label);
        wait(20).await;
        assert_eq!(k.get_active_tele_tool(), tool);
        assert_eq!(made(), at, "a click on the tools does not draw");
        drag(&app, (400.0, 200.0), (600.0, 300.0)).await;
        assert_eq!(made(), at + 1, "{label}");
    }
    click(&app, "Drawing colour 2");
    assert_eq!(k.get_tele_color(), 1);
    click(&app, "Point");
    wait(20).await;
    drag(&app, (500.0, 250.0), (500.0, 250.0)).await;
    assert_eq!(made(), 6);
    // Words are typed beside the tools; the keys are the video's again with
    // the next tool.
    click(&app, "Text");
    wait(20).await;
    let (words, button) = (app.place("Text of the note"), app.place("Text"));
    assert!(
        (middle(words).1 - middle(button).1).abs() < 4.0,
        "beside it"
    );
    click(&app, "Text of the note");
    app.type_text("bq");
    assert!(k.get_tele_text().contains("bq") && !k.get_loop_enabled());
    drag(&app, (450.0, 350.0), (450.0, 350.0)).await;
    assert_eq!(made(), 7);
    click(&app, "Angle");
    wait(20).await;
    app.key("t");
    assert_eq!(k.get_active_tele_tool(), TeleTool::Circle);
    click(&app, "Undo the last drawing");
    assert_eq!(made(), 6);

    // While a note is written, its own field has the tools.
    app.key("a");
    wait(20).await;
    assert!(n.get_writing() == 1 && !there("Close the drawing tools"));
    app.key(Key::Escape);
    wait(20).await;
    assert!(there("Close the drawing tools"));
    // Esc puts them away first, with the pen; a pen's key brings them back.
    app.key("q");
    app.key(Key::Escape);
    wait(20).await;
    assert!(a.get_theatre() && !there("Line"));
    assert_eq!(k.get_active_tele_tool(), TeleTool::None);
    app.key("e");
    wait(20).await;
    assert!(there("Line"));
    click(&app, "Clear all drawings");
    assert_eq!(made(), 0);
    click(&app, "Close the drawing tools");
    wait(20).await;
    assert!(!there("Line") && k.get_active_tele_tool() == TeleTool::None);
    app.key(Key::Escape);
    wait(20).await;
    assert!(!a.get_theatre());
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
}
