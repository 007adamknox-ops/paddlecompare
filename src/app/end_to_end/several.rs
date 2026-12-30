//! Notes with several texts and arcs, their dots on the timeline, what is seen
//! of them where the video stands still, and exports without sound.

use super::*;
use crate::model::TelestratorShape;
use crate::{NotesBridge, SettingsBridge, SpeedBridge};

#[test]
fn notes_with_several_texts_and_arcs_show_while_the_playhead_is_dragged() {
    run_apart("several::writing", |dir| {
        let at = dir.display();
        program(&dir.join("bin/zenity"), &format!("cat '{at}/answer'"));
        video(&dir.join("a.mp4"), "320x180", 25, 8, 880)
            && video(&dir.join("b.mp4"), "320x180", 25, 8, 660)
    });
}

#[test]
#[ignore = "run by notes_with_several_texts_and_arcs_show_while_the_playhead_is_dragged"]
fn writing() {
    play(|dir| async move { writing_script(&dir).await });
}

async fn writing_script(dir: &Path) {
    use slint::platform::Key;
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let k = app.ui.global::<CompareBridge>();
    let n = app.ui.global::<NotesBridge>();
    let s = app.ui.global::<SpeedBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    app.ui
        .window()
        .set_size(slint::LogicalSize::new(1400.0, 900.0));
    let videos = vec![dir.join("a.mp4"), dir.join("b.mp4")];
    app.c.spawn(move |c| c.import_paths(videos));
    until("import", || app.project().sources.len() == 2).await;
    app.cut(0, "Ann", [0, 0, 199]);
    app.cut(1, "Bea", [0, 0, 199]);
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    until("the picture", || k.get_frame().size().width > 0).await;
    let note = |clip: usize| app.project().clips[clip].moment_notes[0].clone();
    let seen = || {
        let areas = n.get_compared_shown();
        let texts = areas.iter().flat_map(|a| {
            let all: Vec<_> = a.notes.iter().chain(a.placed.iter()).collect();
            all
        });
        texts.map(|t| t.text.to_string()).collect::<Vec<_>>()
    };

    // Enter begins a new line, and Ctrl+Enter saves.
    app.c.seek_master(50);
    app.key("a");
    wait(20).await;
    app.type_text("Late");
    app.key(Key::Return);
    app.type_text("here");
    assert_eq!((n.get_text().as_str(), n.get_writing()), ("Late\nhere", 1));
    // A second text, dragged where it belongs and larger.
    click(&app, "Another text in the note");
    wait(20).await;
    assert_eq!((n.get_text().as_str(), n.get_text_index()), ("", 1));
    app.type_text("Lean");
    n.set_text_size(3);
    n.invoke_edited();
    wait(20).await;
    assert_eq!(seen(), ["Late\nhere", "Lean"]);
    let picture = || {
        let [x, y, w, h] = places_of(&app, "ComparisonView::compare-canvas")[0];
        let (pw, ph) = (w.min(h * 16.0 / 9.0), h.min(w * 9.0 / 16.0));
        move |px: f32, py: f32| (x + (w - pw) / 2.0 + px * pw, y + (h - ph) / 2.0 + py * ph)
    };
    let spot = picture();
    // The first one is at the bottom, the other where a new one begins.
    let boxes = || places_of(&app, "NoteBox::touch");
    let high = |b: &[f32; 4]| (middle(*b).1 - spot(0.5, 0.2).1).abs();
    let all = boxes();
    let second = all.iter().min_by(|a, b| high(a).total_cmp(&high(b)));
    drag(&app, middle(*second.expect("the second")), spot(0.3, 0.4)).await;
    assert_eq!((n.get_text_index(), n.get_placed()), (1, true));
    // The first is taken into the field again, and nothing is lost.
    click(&app, "Text 1: Late");
    wait(20).await;
    assert_eq!(n.get_text(), "Late\nhere");
    assert_eq!((n.get_text_size(), n.get_placed()), (0, false));
    assert_eq!(n.get_other_letters(), 4);
    assert_eq!(app.unnamed_controls(), [""; 0]);

    // An arc: its start, its end, and how far it is bent.
    click(&app, "Draw an arc in the note");
    wait(20).await;
    let spot = picture();
    let send = |event| app.ui.window().dispatch_event(event);
    let at = |x, y| {
        let (x, y) = spot(x, y);
        LogicalPosition::new(x, y)
    };
    let button = PointerEventButton::Left;
    let tap = async |x, y| {
        let position = at(x, y);
        send(WindowEvent::PointerMoved { position });
        send(WindowEvent::PointerPressed { position, button });
        send(WindowEvent::PointerReleased { position, button });
        wait(20).await;
    };
    let draft = || match app.c.state.borrow().compare.tele_draft {
        Some(TelestratorShape::Arc { to, via, .. }) => (to, via),
        ref other => panic!("{other:?}"),
    };
    let near = |p: Pt, x: f32, y: f32| (p.x - x).abs() < 0.02 && (p.y - y).abs() < 0.02;
    tap(0.2, 0.6).await;
    // It goes with the pointer without a button held.
    send(WindowEvent::PointerMoved {
        position: at(0.5, 0.5),
    });
    assert!(near(draft().0, 0.5, 0.5));
    tap(0.6, 0.6).await;
    send(WindowEvent::PointerMoved {
        position: at(0.4, 0.3),
    });
    assert!(near(draft().0, 0.6, 0.6) && near(draft().1, 0.4, 0.3));
    assert_eq!(n.get_drawn(), 0);
    tap(0.4, 0.2).await;
    assert_eq!(n.get_drawn(), 1);
    // It can be dragged to its end as well.
    drag(&app, spot(0.7, 0.7), spot(0.9, 0.7)).await;
    tap(0.8, 0.8).await;
    assert_eq!(n.get_drawn(), 2);
    app.save_note();
    wait(20).await;
    assert_eq!(n.get_writing(), -1);
    let written = note(0);
    assert_eq!((written.frame, written.text.as_str()), (50, "Late\nhere"));
    assert_eq!((written.size, written.place), (None, None));
    let [more] = &written.more[..] else {
        panic!("{:?}", written.more);
    };
    assert_eq!(
        (more.text.as_str(), more.size),
        ("Lean", Some(crate::model::NoteSize::Large))
    );
    assert!(near(more.place.expect("a place"), 0.3, 0.4));
    let [TelestratorShape::Arc { from, to, via, .. }, _] = written.drawings[..] else {
        panic!("{:?}", written.drawings);
    };
    assert!(near(from, 0.2, 0.6) && near(to, 0.6, 0.6) && near(via, 0.4, 0.2));
    assert_eq!(app.project().app_needed(), "0.5.0");

    // Dragging along the timeline, the note is there for as long as it lasts,
    // and all of its drawing.
    let lines = || {
        let rows = &app.c.compare_overlay.paths;
        rows.iter().map(|p| p.commands.len()).sum::<usize>()
    };
    let frames = (written.shown_for() * 25.0) as i64;
    app.c.seek_master(50);
    let whole = lines();
    assert!(whole > 0);
    for (at, there) in [(49, false), (51, true), (50 + frames - 1, true)] {
        app.c.seek_master(at);
        assert_eq!(
            (seen().len(), lines() > 0),
            (if there { 2 } else { 0 }, there)
        );
        assert!(!there || lines() == whole, "all of it at {at}");
    }
    app.c.seek_master(50 + frames);
    assert!(seen().is_empty() && lines() == 0);

    // In theatre mode the controls do not cover it, nor does its own field.
    app.c.seek_master(60);
    a.set_theatre(true);
    wait(50).await;
    let size = app.ui.window().size().to_logical(1.0);
    send(WindowEvent::PointerMoved {
        position: LogicalPosition::new(size.width / 2.0, size.height - 5.0),
    });
    wait(50).await;
    let below = |upper: &str, lower: &str| {
        let ([_, y, _, h], [_, to, ..]) = (app.place(upper), app.place(lower));
        assert!(y + h <= to, "{upper} at {y} + {h}, {lower} at {to}");
    };
    below("Late\nhere", "Position in the video, in percent");
    app.c.seek_master(50);
    app.key("a");
    wait(50).await;
    below("Late\nhere", "Record a voice for this note");
    app.key(Key::Escape);
    a.set_theatre(false);
    wait(50).await;

    // Its dot has the colour of its run, and says for how long it shows.
    app.c.seek_master(150);
    app.key("a");
    wait(20).await;
    app.type_text("Good");
    click(&app, "Note for Bea");
    click(&app, "The video freezes");
    app.save_note();
    wait(20).await;
    let grips: Vec<_> = s.get_compared_grips().iter().collect();
    let rows: Vec<_> = n.get_compared_notes().iter().collect();
    assert_eq!((grips.len(), rows.len()), (2, 2));
    for (grip, row) in grips.iter().zip(&rows) {
        assert_eq!((grip.color, grip.clip), (row.color, row.clip));
    }
    assert!(grips[0].color != grips[1].color);
    let long = (grips[0].until - grips[0].pos) * 199.0;
    assert!((long - frames as f32).abs() < 1.1, "{long} of {frames}");
    assert!(grips[1].until < 0.0, "the video waits");
    // The pointer on one lights up the other.
    k.set_side_tab(3);
    wait(50).await;
    let dots = places_of(&app, "TimelineBar::grip");
    let (x, y) = middle(dots[1]);
    send(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    wait(20).await;
    assert_eq!(
        (n.get_pointed_clip(), n.get_pointed_frame()),
        (rows[1].clip, 150)
    );
    let (x, y) = middle(app.place("Change the note: Ann, +00:02.000"));
    send(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    wait(20).await;
    assert_eq!(
        (n.get_pointed_clip(), n.get_pointed_frame()),
        (rows[0].clip, 50)
    );

    // All of it can be slower.
    s.invoke_whole(1);
    let parts = |clip: usize| app.project().clips[clip].speed_parts.clone();
    assert_eq!([parts(0).len(), parts(1).len()], [1, 1]);
    // Their bands lie over each other, and say the speed once.
    let mut said: Vec<_> = s.get_compared_bands().iter().map(|b| b.label).collect();
    said.sort();
    assert_eq!(said, ["", "¼×"]);
    a.invoke_undo();
    assert_eq!([parts(0).len(), parts(1).len()], [0, 0], "in one step");

    // The sound button mutes exports too.
    let toggle = || {
        a.set_sound_on(!a.get_sound_on());
        a.invoke_sound_toggled();
    };
    assert!(k.get_export_sound());
    toggle();
    assert!(!k.get_export_sound());
    app.c.seek_master(40);
    k.invoke_export_mark_in();
    app.c.seek_master(64);
    k.invoke_export_mark_out();
    for (name, sound) in [("quiet.mp4", false), ("loud.mp4", true)] {
        k.set_export_sound(sound);
        let out = dir.join(name);
        fs::write(dir.join("answer"), out.display().to_string()).expect("answer");
        k.invoke_export_mp4();
        until("the video", || out.exists()).await;
        until("the end of the job", || a.get_jobs().row_count() == 0).await;
        assert_eq!(a.get_error(), "");
        let kinds = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_type"])
            .args(["-of", "csv=p=0"])
            .arg(&out)
            .output()
            .expect("ffprobe");
        let kinds = String::from_utf8_lossy(&kinds.stdout);
        assert_eq!(kinds.contains("audio"), sound, "{name}: {kinds}");
    }
    toggle();
    assert!(k.get_export_sound());
}
