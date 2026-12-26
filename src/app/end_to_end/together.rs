//! Features used while others are at work: exports of a project that goes on
//! changing, a video that was moved, points and gates put right.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::*;
use crate::{EditorTool, LeaderboardBridge, SettingsBridge};

#[test]
fn exports_and_moved_videos_get_along_with_the_rest() {
    run_apart("together::working", |dir| {
        let at = dir.display();
        // Answers a file dialog once there is an answer, and takes it away.
        program(
            &dir.join("bin/zenity"),
            &format!(
                "while ! test -e '{at}/answer'; do sleep 0.02; done\nmv '{at}/answer' '{at}/given' && cat '{at}/given'"
            ),
        );
        video(&dir.join("a.mp4"), "320x180", 25, 4, 440)
            && video(&dir.join("b.mp4"), "320x180", 25, 4, 880)
            && video(&dir.join("c.mp4"), "320x180", 25, 4, 660)
    });
}

#[test]
#[ignore = "run by exports_and_moved_videos_get_along_with_the_rest"]
fn working() {
    play(|dir| async move { working_script(&dir).await });
}

async fn working_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let e = app.ui.global::<EditorBridge>();
    let k = app.ui.global::<CompareBridge>();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let videos = ["a", "b", "c"].map(|v| dir.join(format!("{v}.mp4")));
    app.c.spawn(move |c| c.import_paths(videos.to_vec()));
    until("import", || app.project().sources.len() == 3).await;
    for (i, name) in [(0, "Ann"), (1, "Bea"), (2, "Cy")] {
        app.cut(i, name, [0, 10, 80]);
    }
    let answer = |name: &str| {
        let part = dir.join("answer.part");
        fs::write(&part, format!("{}\n", dir.join(name).display())).expect("answer");
        fs::rename(part, dir.join("answer")).expect("answer");
    };
    let done = || a.get_jobs().row_count() == 0;
    let frames = |name: &str| {
        let info = crate::video::probe(&dir.join(name)).expect("probe");
        (info.total_frames, info.width)
    };

    // A gate drawn after another was deleted has a name of its own.
    let gate = |x: f32| {
        if e.get_active_tool() != EditorTool::SplitGate {
            e.invoke_select_tool(EditorTool::SplitGate);
        }
        e.set_gate_kind(1);
        e.invoke_canvas_pressed(x, 0.2);
        e.invoke_canvas_dragged(x, 0.8);
        e.invoke_canvas_released(x, 0.8);
    };
    let gates = || -> Vec<String> {
        let p = app.project();
        p.setup.gates.into_iter().map(|g| g.name).collect()
    };
    gate(0.3);
    gate(0.5);
    e.invoke_delete_gate(0);
    gate(0.7);
    assert_eq!(gates(), ["Gate 3 · Split", "Gate 4 · Split"]);
    e.invoke_select_tool(EditorTool::SplitGate);

    // A point of the tracker's that was put right by hand stays there.
    let key = |frame, score| HullKeyFrame {
        frame,
        bow: Pt::new(0.4, 0.1),
        stern: Pt::new(0.2, 0.1),
        score,
    };
    app.c.edit_draft(|ed| {
        ed.draft.hull_keys = vec![key(10, Some(0.9)), key(20, Some(0.1)), key(30, Some(0.9))];
    });
    e.invoke_jump_to(20);
    e.invoke_canvas_pressed(0.4, 0.1);
    // Meanwhile the tracker finds an earlier one.
    app.c
        .edit_draft(|ed| ed.draft.upsert_hull_key(key(5, Some(0.9))));
    e.invoke_canvas_dragged(0.45, 0.4);
    e.invoke_canvas_released(0.45, 0.4);
    let keys = app.c.state.borrow().editor.draft.hull_keys.clone();
    assert_eq!(keys[1].bow, Pt::new(0.4, 0.1), "another point was moved");
    e.invoke_smooth_track();
    let keys = app.c.state.borrow().editor.draft.hull_keys.clone();
    assert_eq!((keys[2].frame, keys[2].score), (20, None));
    assert_eq!(keys[2].bow, Pt::new(0.45, 0.4));

    // Exports show the project as it was when they were asked for.
    app.show_tab(1);
    for i in 0..3 {
        k.invoke_add_layer(i);
    }
    app.c.seek_master(0);
    until("the picture", || k.get_frame().size().width > 0).await;
    let whole = app.project();
    k.invoke_export_mp4();
    // Not a video of the kind ".2".
    answer("Run 1.2");
    until("the export", || !done()).await;
    k.set_layout(1);
    k.invoke_toggles_changed();
    k.invoke_remove_layer(0);
    k.invoke_nudge(0, 30);
    a.invoke_undo();
    k.invoke_compute_metrics();
    app.show_tab(0);
    e.invoke_select_source(0);
    e.invoke_auto_split();
    e.invoke_delete_clip(0);
    until("the export and the rest", done).await;
    assert_eq!(a.get_error(), "");
    assert_eq!(frames("Run 1.2.mp4"), (81, 320));

    app.c.replace_project(whole.clone(), None);
    app.show_tab(1);
    k.set_layout(1);
    k.invoke_toggles_changed();
    for (what, name) in [("png", "still"), ("gif", "loop"), ("phone", "small")] {
        match what {
            "png" => k.invoke_export_png(),
            "gif" => k.invoke_export_gif(),
            _ => k.invoke_export_phone(),
        }
        answer(name);
        until("a job", || !done() || !a.get_error().is_empty()).await;
        // Another project takes its place at once: it is written all the same.
        app.c.replace_project(Project::new(), None);
        until(name, done).await;
        assert_eq!(a.get_error(), "", "{name}");
        app.c.replace_project(whole.clone(), None);
        k.set_layout(1);
        k.invoke_toggles_changed();
    }
    assert!(dir.join("still.png").is_file() && dir.join("loop.gif").is_file());
    assert_eq!(frames("small.mp4").0, 81);

    // One file for the comparison and one for each run.
    app.c.observe_history();
    fs::create_dir(dir.join("all")).expect("dir");
    k.invoke_export_batch();
    answer("all");
    until("the batch", || !done()).await;
    k.invoke_remove_layer(2);
    until("all of them", done).await;
    assert_eq!(a.get_error(), "");
    let made = fs::read_dir(dir.join("all")).expect("dir").flatten();
    let mut made: Vec<_> = made
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect();
    made.sort();
    assert_eq!(
        made,
        ["01_Ann.mp4", "02_Bea.mp4", "03_Cy.mp4", "comparison.mp4"]
    );
    a.invoke_undo();

    k.invoke_export_report();
    answer("Report 26.12");
    until("the report", || dir.join("Report 26.12.pdf").is_file()).await;
    until("the end of it", done).await;
    app.show_tab(2);
    app.ui.global::<LeaderboardBridge>().invoke_export_csv();
    answer("times");
    until("the table", || dir.join("times.csv").is_file()).await;

    // Sound says how the runs lie on sync 1, whichever was looked at.
    app.show_tab(1);
    k.invoke_set_sync_slot(1);
    let listening = Arc::new(AtomicBool::new(false));
    *app.c.sound_cancel.borrow_mut() = Some(Arc::clone(&listening));
    let [ann, bea] = [0, 1].map(|i| app.project().comparison[i].clip_id);
    let heard = vec![Ok((0.4, 5.0))];
    app.c.on_sound_synced(&listening, &[(ann, bea)], heard);
    assert_eq!(app.project().comparison[1].frame_offset, -10);
    assert_eq!(k.get_sync_slot(), 0);

    // A group is loaded while the layers from before are measured: nothing of
    // that comes into the new comparison.
    app.show_tab(1);
    k.invoke_new_group("Two".into());
    k.invoke_remove_from_group(0);
    k.invoke_compute_metrics();
    k.invoke_load_group();
    wait(700).await;
    assert_eq!(app.project().comparison.len(), 2);
    assert!(app.c.state.borrow().compare.metrics.is_empty() && done());

    // Videos in another folder are found again, and stay found.
    app.c.replace_project(whole.clone(), None);
    app.show_tab(0);
    app.c.observe_history();
    app.c.select_clip_by_id(whole.clips[0].id);
    e.set_clip_name("Anna".into());
    e.invoke_save_clip();
    app.c.end_undo_step();
    fs::create_dir(dir.join("moved")).expect("dir");
    for v in ["a", "b", "c"] {
        let (from, to) = (format!("{v}.mp4"), format!("moved/{v}.mp4"));
        fs::rename(dir.join(from), dir.join(to)).expect("move");
    }
    a.invoke_locate_missing();
    answer("moved/a.mp4");
    let found = || {
        let p = app.project();
        p.sources.iter().all(|s| s.file_path.is_file())
    };
    until("the videos", found).await;
    let said = || a.get_notice().contains("Found 3 videos");
    until("what follows", said).await;
    app.c.end_undo_step();
    while a.get_can_undo() {
        a.invoke_undo();
    }
    assert_eq!(app.project().clips[0].name, "Ann");
    assert!(found(), "undo lost the videos again");
    while a.get_can_redo() {
        a.invoke_redo();
    }
    assert!(found() && app.project().clips[0].name == "Anna");
    assert_eq!(a.get_error(), "");

    // Small copies are made also of a video that comes in while others are.
    app.c.replace_project(Project::new(), None);
    app.ui.global::<SettingsBridge>().set_auto_proxies(true);
    let import = |name: &str| {
        let video = vec![dir.join("moved").join(name)];
        app.c.spawn(move |c| c.import_paths(video));
    };
    import("a.mp4");
    until("copying", || a.get_building_proxies()).await;
    import("b.mp4");
    until("both", || app.project().sources.len() == 2 && done()).await;
    for s in &app.project().sources {
        let copy = crate::video::proxy_cache::lookup(&s.file_path);
        assert!(copy.is_some(), "{}", s.display_name);
    }
    app.c.shutdown();
    app.ui.hide().expect("hide");
}
