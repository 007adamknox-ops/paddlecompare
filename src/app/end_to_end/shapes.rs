//! Picture shapes: picked for a clip, for the comparison and for exports, and
//! what is seen of it.

use super::*;
use crate::model::Shape;
use crate::{SettingsBridge, ShapeBridge};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK: [u8; 3] = [0, 0, 0];

/// Red at the left, blue in the middle and green at the right.
fn flag(path: &Path, (w, h): (u32, u32)) -> bool {
    let filter = format!(
        "color=c=0x0000ff:size={w}x{h}:rate=25:duration=3,drawbox=x=0:y=0:w={q}:h={h}:color=0xff0000:t=fill,drawbox=x={r}:y=0:w={q}:h={h}:color=0x00ff00:t=fill,format=yuv444p",
        q = w / 4,
        r = w - w / 4
    );
    Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", &filter])
        .args(["-c:v", "ffv1"])
        .arg(path)
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn runs_have_the_picture_shape_that_is_picked() {
    run_apart("shapes::picking", |dir| {
        let at = dir.display();
        program(
            &dir.join("bin/zenity"),
            &format!(
                "while ! test -e '{at}/answer'; do sleep 0.02; done\nmv '{at}/answer' '{at}/given' && cat '{at}/given'"
            ),
        );
        flag(&dir.join("a.mkv"), (320, 180)) && flag(&dir.join("b.mkv"), (320, 180))
    });
}

#[test]
#[ignore = "run by runs_have_the_picture_shape_that_is_picked"]
fn picking() {
    play(|dir| async move { picking_script(&dir).await });
}

/// The colour at a place of a picture, given from 0 to 1, if it is a plain one.
fn colour(width: u32, height: u32, rgba: &[u8], (x, y): (f32, f32)) -> [u8; 3] {
    let at = |p: f32, n: u32| ((p * n as f32) as u32).min(n - 1);
    let i = (at(y, height) * width + at(x, width)) as usize * 4;
    [0, 1, 2].map(|c| if rgba[i + c] > 127 { 255 } else { 0 })
}

async fn picking_script(dir: &Path) {
    let app = start();
    let a = app.ui.global::<AppBridge>();
    let e = app.ui.global::<EditorBridge>();
    let k = app.ui.global::<CompareBridge>();
    let b = app.ui.global::<ShapeBridge>();
    let s = app.ui.global::<SettingsBridge>();
    s.set_auto_proxies(false);
    let videos = ["a", "b"].map(|v| dir.join(format!("{v}.mkv")));
    app.c.spawn(move |c| c.import_paths(videos.to_vec()));
    until("import", || app.project().sources.len() == 2).await;
    for (i, name) in [(0, "Ann"), (1, "Bea")] {
        app.cut(i, name, [0, 10, 60]);
    }
    // No lines over the pictures.
    k.set_show_hud(false);
    let size = || {
        let s = k.get_frame().size();
        (s.width, s.height)
    };
    let seen = |at: (f32, f32)| {
        let p = k.get_frame().to_rgba8().expect("a picture");
        colour(p.width(), p.height(), p.as_bytes(), at)
    };
    let shape = |name: &str| {
        let names: Vec<String> = b.get_clip_choices().iter().map(Into::into).collect();
        names.iter().position(|n| n.starts_with(name)).expect(name) as i32
    };
    let framing = |i: usize| app.project().clips[i].framing;

    // A new clip is as filmed; the second one becomes a square.
    assert_eq!((b.get_clip(), b.get_clip_note().as_str()), (0, ""));
    b.set_clip(shape("1:1"));
    b.invoke_clip_picked();
    assert_eq!(framing(1).map(|f| f.shape), Shape::parse("1:1"));
    assert!(!b.get_clip_follows() && b.get_clip_note().contains("Drag"));
    // The box is moved to the left end of the picture, and not over it.
    e.invoke_canvas_pressed(0.5, 0.5);
    e.invoke_canvas_dragged(0.4, 0.6);
    assert!((framing(1).expect("a shape").at.x - 0.4).abs() < 1e-3);
    e.invoke_canvas_dragged(0.0, 0.5);
    e.invoke_canvas_released(0.0, 0.5);
    let at = framing(1).expect("a shape").at;
    assert!((at.x - 90.0 / 320.0).abs() < 1e-3 && at.y == 0.5, "{at:?}");
    // Beside it there is nothing to drag.
    e.invoke_canvas_pressed(0.9, 0.5);
    e.invoke_canvas_dragged(0.7, 0.5);
    e.invoke_canvas_released(0.7, 0.5);
    assert_eq!(framing(1).expect("a shape").at, at);
    app.c.end_undo_step();

    // Another clip keeps its own shape, and the list follows.
    e.invoke_select_clip(0);
    assert_eq!(b.get_clip(), 0);
    e.invoke_new_clip();
    assert_eq!(b.get_clip(), 0);
    e.invoke_select_clip(1);
    assert_eq!(b.get_clip(), shape("1:1"));

    // Side by side: the square has bars beside it.
    app.show_tab(1);
    k.invoke_add_layer(0);
    k.invoke_add_layer(1);
    k.set_layout(1);
    k.invoke_toggles_changed();
    until("two tiles", || size() == (640, 180)).await;
    assert_eq!(
        [0.05, 0.25, 0.45].map(|x| seen((x, 0.5))),
        [RED, BLUE, GREEN]
    );
    // 180 of 320 in the middle of the second tile, red up to 80 of it.
    let second = [0.55, 0.62, 0.78, 0.88, 0.95];
    assert_eq!(
        second.map(|x| seen((x, 0.5))),
        [BLACK, RED, BLUE, BLUE, BLACK]
    );
    // A drawing goes to the place of the video it is over, also from the bar.
    k.invoke_select_tele_tool(crate::TeleTool::Line);
    k.invoke_canvas_pressed(0.75, 0.5);
    k.invoke_canvas_dragged(0.99, 0.5);
    k.invoke_canvas_released(0.99, 0.5);
    k.invoke_select_tele_tool(crate::TeleTool::Line);
    let drawn = app.project().annotations.pop().expect("a line");
    let crate::model::TelestratorShape::Line { from, to, .. } = drawn.shape else {
        panic!("not a line");
    };
    assert!((from.x - 90.0 / 320.0).abs() < 0.01, "{from:?}");
    assert!((to.x - 180.0 / 320.0).abs() < 0.01, "{to:?}");
    k.invoke_tele_clear();

    // One shape for all, from Settings: that of the lowest run, so no bars.
    s.set_one_shape(1);
    s.invoke_changed();
    until("no bars", || seen((0.55, 0.5)) == RED).await;
    assert_eq!((size(), seen((0.95, 0.5))), ((640, 180), GREEN));
    s.set_one_shape(0);
    s.invoke_changed();
    // One that is picked for the comparison: both upright. The clips keep theirs.
    let pick = |name: &str| {
        let names: Vec<String> = b.get_compare_choices().iter().map(Into::into).collect();
        b.set_compare(names.iter().position(|n| n.starts_with(name)).expect(name) as i32);
        b.invoke_compare_picked();
    };
    pick("9:16");
    until("two upright", || size() == (204, 180)).await;
    assert_eq!(
        [0.02, 0.25, 0.48].map(|x| seen((x, 0.5))),
        [BLUE, BLUE, BLUE]
    );
    // The place that was picked for the square holds for it too.
    assert_eq!([0.52, 0.98].map(|x| seen((x, 0.5))), [RED, BLUE]);
    assert_eq!(framing(1).map(|f| f.shape), Shape::parse("1:1"));
    // A typed one.
    pick("Type");
    b.set_compare_text("2:1".into());
    b.invoke_compare_typed();
    until("two wide", || size() == (640, 160)).await;
    b.set_compare_text("2:".into());
    b.invoke_compare_typed();
    pick("As filmed");
    until("whole", || seen((0.95, 0.5)) == GREEN).await;
    pick("Each");

    // Over each other: the lowest run decides, and the others show the same part.
    k.set_layout(0);
    k.invoke_toggles_changed();
    until("an overlay", || size() == (320, 180)).await;
    k.invoke_move_layer(1, -1);
    until("a square", || size() == (180, 180)).await;
    assert_eq!([0.1, 0.9].map(|x| seen((x, 0.5))), [RED, BLUE]);

    // Exports have their own shape and size.
    let choice = |name: &str| {
        let names: Vec<String> = b.get_export_choices().iter().map(Into::into).collect();
        names.iter().position(|n| n.starts_with(name)).expect(name) as i32
    };
    assert_eq!(b.get_export_note(), "180 × 180 pixels.");
    b.set_export(choice("9:16"));
    b.set_export_size(1);
    b.invoke_export_picked();
    assert_eq!(
        b.get_export_note(),
        "720 × 1280 pixels. Softer than filmed: enlarged up to 4.0 times."
    );
    let done = || a.get_jobs().row_count() == 0;
    let answer = |name: &str| {
        let part = dir.join("answer.part");
        fs::write(&part, format!("{}\n", dir.join(name).display())).expect("answer");
        fs::rename(part, dir.join("answer")).expect("answer");
    };
    k.invoke_export_png();
    answer("still.png");
    until("a still", || dir.join("still.png").is_file() && done()).await;
    let decoder = png::Decoder::new(std::io::BufReader::new(
        fs::File::open(dir.join("still.png")).expect("still"),
    ));
    let mut reader = decoder.read_info().expect("a picture");
    let mut pixels = vec![0; reader.output_buffer_size().expect("size")];
    let info = reader.next_frame(&mut pixels).expect("a picture");
    assert_eq!((info.width, info.height), (720, 1280));
    let still = |x, y| colour(info.width, info.height, &pixels, (x, y));
    assert_eq!([still(0.5, 0.1), still(0.5, 0.9)], [BLACK; 2]);
    assert_eq!([still(0.1, 0.5), still(0.9, 0.5)], [RED, BLUE]);
    k.invoke_export_mp4();
    answer("video.mp4");
    until("a video", || dir.join("video.mp4").is_file() && done()).await;
    let video = crate::video::probe(&dir.join("video.mp4")).expect("probe");
    assert_eq!(
        (video.width, video.height, video.total_frames),
        (720, 1280, 61)
    );
    assert_eq!(a.get_error(), "");

    // Undo takes the shape away again, and the file keeps it.
    let file = dir.join("shapes.json");
    app.project().save(&file).expect("save");
    let opened = Project::load(&file).expect("open");
    assert_eq!(opened.clips[1].framing, framing(1));
    app.show_tab(0);
    e.invoke_select_clip(1);
    app.c.end_undo_step();
    b.set_clip(shape("Type"));
    b.invoke_clip_picked();
    assert_eq!(b.get_clip_text(), "1:1");
    b.set_clip_text("5:".into());
    b.invoke_clip_typed();
    assert!(b.get_clip_note().contains("5:7"));
    assert_eq!(framing(1).map(|f| f.shape), Shape::parse("1:1"));
    b.set_clip_text("5:7".into());
    b.invoke_clip_typed();
    assert_eq!(framing(1).map(|f| f.shape), Shape::parse("5:7"));
    app.c.end_undo_step();
    a.invoke_undo();
    assert_eq!(framing(1).map(|f| f.shape), Shape::parse("1:1"));
    assert_eq!(b.get_clip(), shape("1:1"));

    // With a track the picture follows the boat, which can be kept at the side.
    app.c.edit_draft(|ed| {
        ed.draft.hull_keys = [(0, 0.3), (60, 0.7)]
            .map(|(f, x)| HullKeyFrame::manual(f, Pt::new(x + 0.05, 0.5), Pt::new(x - 0.05, 0.5)))
            .to_vec();
    });
    assert!(b.get_clip_follows() && b.get_clip_note().contains("follows"));
    b.set_boat_x(0.25);
    b.invoke_boat_moved();
    assert_eq!(framing(1).expect("a shape").boat, Pt::new(0.25, 0.5));
    b.set_clip(0);
    b.invoke_clip_picked();
    assert_eq!(framing(1), None);
    assert!(!b.get_clip_follows());
}
