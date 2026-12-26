//! Everything the screens can ask for, in an order nobody would think of. After
//! each step one undo has to bring back what was there, one redo what came of
//! it, and the project has to come out of a file as it went in.

use super::*;
use crate::model::{ClipCut, ClipId, SourceId};
use crate::{EditorTool, SettingsBridge, ShapeBridge};

/// Numbers that look random, and are the same every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) % n
    }

    /// A row of a short list, now and then one that is not there.
    fn row(&mut self) -> i32 {
        self.below(6) as i32 - 1
    }

    fn part(&mut self) -> f32 {
        self.below(1001) as f32 / 1000.0
    }

    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }
}

/// What undo is about.
#[derive(Clone, PartialEq, Debug)]
struct Work {
    project: Project,
    draft: ClipCut,
    editing: Option<ClipId>,
    marks: [Option<u64>; 3],
    video: Option<SourceId>,
}

impl App {
    fn work(&self) -> Work {
        let st = self.c.state.borrow();
        let ed = &st.editor;
        Work {
            project: st.project.clone(),
            draft: ed.draft.clone(),
            editing: ed.editing,
            marks: [ed.mark_in, ed.mark_out, ed.mark_sync],
            video: ed.active,
        }
    }

    /// Does one thing; its name and what it was given.
    fn do_something(&self, d: &mut Dice, busy: bool) -> String {
        let n = self.ui.global::<NotesBridge>();
        let a = self.ui.global::<AppBridge>();
        let e = self.ui.global::<EditorBridge>();
        let k = self.ui.global::<CompareBridge>();
        let l = self.ui.global::<LeaderboardBridge>();
        let s = self.ui.global::<SettingsBridge>();
        let b = self.ui.global::<ShapeBridge>();
        let (r, q, x, y, on) = (d.row(), d.row(), d.part(), d.part(), d.yes());
        let words = ["", "Gate", "Ä b/c \"x\"", "12,5", "0", "-3", "abc", "1e9"];
        let word: slint::SharedString = words[d.below(8) as usize].into();
        let given = format!("{r} {q} {x} {y} {on} “{word}”");
        macro_rules! one_of {
            ($($name:literal => $what:expr,)*) => {{
                let names = [$($name),*];
                let n = names[d.below(names.len() as u64) as usize];
                match n { $($name => { let _ = $what; })* _ => unreachable!() }
                n
            }};
        }
        // Only what is on the screen can be pressed.
        let done = if d.below(10) == 0 {
            one_of! {
            "tab" => self.show_tab(r.clamp(0, 2)),
            "another tab" => self.show_tab(q.clamp(0, 2)),
            "write note" => n.invoke_write(),
            "write another note" => n.invoke_write(),
            "note text" => {
                n.set_text(word.clone());
                n.set_freeze(on);
                n.set_seconds(words[d.below(8) as usize].into())
            },
            "note done" => n.invoke_done(),
            "note left" => n.invoke_leave(),
            "note of another" => n.invoke_choose_run(r),
            "next note" => n.invoke_step(if on { 1 } else { -1 }),
            "note of the list" => {
                let list = if a.get_current_tab() == 0 { n.get_clip_notes() } else { n.get_compared_notes() };
                if let Some(note) = list.row_data(q.max(0) as usize) {
                    match r { 0 => n.invoke_remove(note), 1 => n.invoke_change(note), _ => n.invoke_go(note) }
                }
            },
            "key" => {
                use slint::platform::Key;
                const KEYS: [&str; 24] = ["i", "o", "x", "p", "s", "b", "a", "g", "j", "k", "l", " ", "+", "-", ".", ",", "?", "[", "]", "1", "2", "z", "m", "r"];
                match d.below(30) {
                    24 => self.key(Key::Escape),
                    25 => self.key(Key::Return),
                    26 => self.key(Key::LeftArrow),
                    27 => self.key(Key::RightArrow),
                    28 => self.key(Key::Delete),
                    29 => self.key(Key::Tab),
                    i => self.key(KEYS[i as usize]),
                }
            },
            "same project again" => if busy && d.below(4) == 0 {
                let p = self.project();
                self.c.replace_project(p, None)
            },
            "theatre" => a.invoke_toggle_theatre(),
            "settings" => {
                s.set_line_scale(0.5 + x);
                s.set_key_size(0.5 + y);
                s.set_layer_opacity(x);
                s.set_light_theme(on);
                s.invoke_changed()
            },
            "reset settings" => s.invoke_reset(),
            "undo" => a.invoke_undo(),
            "redo" => a.invoke_redo(),
            }
        } else {
            match a.get_current_tab() {
                0 => one_of! {
                "select source" => e.invoke_select_source(r),
                "scrub" => e.invoke_scrub(x),
                "scrub on" => e.invoke_scrub(y),
                "step" => e.invoke_step(r * 7),
                "shuttle" => e.invoke_shuttle(r.min(1)),
                "play" => e.invoke_toggle_play(),
                "in" => e.invoke_set_in(),
                "out" => e.invoke_set_out(),
                "sync" => e.invoke_set_sync(),
                "sync 2" => e.invoke_set_extra_sync(r),
                "no sync 2" => e.invoke_clear_extra_sync(r),
                "jump" => e.invoke_jump_to(r * 20),
                "stroke" => e.invoke_toggle_stroke(),
                "track" => if busy { e.invoke_auto_track() },
                "track back" => if busy { e.invoke_auto_track_back() },
                "track between" => if busy { e.invoke_retrack_between() },
                "track all" => if busy { e.invoke_track_all() },
                "stop" => e.invoke_stop_track(),
                "split" => if busy { e.invoke_auto_split() },
                "find strokes" => e.invoke_find_strokes(),
                "pause" => e.invoke_toggle_pause(),
                "penalty" => e.invoke_add_gate_penalty(r, if on { 2 } else { 50 }),
                "no penalty" => e.invoke_remove_gate_penalty(r),
                "run details" => {
                    e.set_paddler(word.clone());
                    e.set_notes(word.clone());
                    e.set_discipline(r);
                    e.set_boat_class(q);
                    e.set_penalty(r);
                    e.invoke_run_edited()
                },
                "select clip" => e.invoke_select_clip(r),
                "save clip" => { e.set_clip_name(word.clone()); e.invoke_save_clip() },
                "save clip again" => e.invoke_save_clip(),
                "new clip" => e.invoke_new_clip(),
                "delete clip" => if on { e.invoke_delete_clip(r) },
                "remove video" => if d.below(8) == 0 { e.invoke_remove_source(r) },
                "tool" => {
                    e.set_gate_kind(q.clamp(0, 2));
                    e.set_water_kind(q.clamp(0, 3));
                    e.invoke_select_tool(self.tool(r, q))
                },
                "click" => { e.invoke_canvas_pressed(x, y); e.invoke_canvas_released(x, y) },
                "click there" => { e.invoke_canvas_pressed(y, x); e.invoke_canvas_released(y, x) },
                "drag" => {
                    e.invoke_canvas_pressed(x, y);
                    e.invoke_canvas_dragged(y, x);
                    e.invoke_canvas_released(y, x)
                },
                "finish shape" => e.invoke_finish_shape(),
                "cancel shape" => e.invoke_cancel_shape(),
                "scope" => { e.set_setup_scope(i32::from(on)); e.invoke_scope_changed() },
                "save setup" => { e.set_setup_template_name(word.clone()); e.invoke_save_setup_template() },
                "apply setup" => { e.set_setup_template_index(r); e.invoke_apply_setup_template() },
                "delete setup" => { e.set_setup_template_index(r); e.invoke_delete_setup_template() },
                "record marker" => e.invoke_record_marker(r),
                "clear marker" => e.invoke_clear_marker_crossing(r),
                "delete marker" => e.invoke_delete_marker(r),
                "sync to marker" => e.invoke_sync_to_marker(r),
                "gate distance" => e.invoke_set_gate_distance(r, word.clone()),
                "rename" => e.invoke_rename_trigger(on, r, word.clone()),
                "record gate" => e.invoke_record_gate(r),
                "clear gate" => e.invoke_clear_gate_crossing(r),
                "delete gate" => e.invoke_delete_gate(r),
                "auto gates" => e.invoke_auto_gates(),
                "calibrate" => { e.set_calib_boat_m(word.clone()); e.invoke_calib_from_boat(on) },
                "calibration fields" => { e.set_calib_meters(word.clone()); e.set_calib_width(word.clone()) },
                "wizard" => e.invoke_open_calib_wizard(),
                "no calibration" => e.invoke_clear_calibration(),
                "delete key" => e.invoke_delete_hull_key(),
                "boat" => self.c.edit_draft(|ed| {
                    let (bow, stern) = (Pt::new(x, y), Pt::new((x + 0.2).min(1.0), y));
                    ed.draft.upsert_hull_key(HullKeyFrame::manual(ed.frame, bow, stern));
                }),
                "copy to clips" => {
                    e.invoke_open_copy();
                    e.invoke_copy_tick_all(true);
                    e.set_copy_marks(on);
                    e.set_copy_track(x > 0.5);
                    e.set_copy_setup(y > 0.5);
                    e.invoke_apply_copy()
                },
                "doubtful" => e.invoke_go_doubtful(if on { 1 } else { -1 }),
                "accept" => e.invoke_accept_key(),
                "smooth" => e.invoke_smooth_track(),
                "zoom" => e.invoke_set_zoom_enabled(on),
                "zoom values" => {
                    e.set_zoom_mode(i32::from(on));
                    e.set_zoom_fill(x);
                    e.set_zoom_factor(1.0 + y * 7.0);
                    e.invoke_zoom_edited()
                },
                "shape" => { b.set_clip(r.clamp(0, 9)); b.invoke_clip_picked() },
                "typed shape" => {
                    b.set_clip(9);
                    b.set_clip_text(if on { "5:7".into() } else { word.clone() });
                    b.invoke_clip_typed()
                },
                "boat place" => { b.set_boat_x(x); b.set_boat_y(y); b.invoke_boat_moved() },
                "straighten" => e.invoke_set_straightened(on),
                "lens" => {
                    e.set_lens_degrees(60.0 + x * 100.0);
                    e.invoke_lens_edited();
                    e.invoke_lens_released()
                },
                "clear hull" => e.invoke_clear_hull(),
                "no water" => e.invoke_undo_water(),
                "no horizon" => e.invoke_clear_horizon(),
                "no area" => e.invoke_clear_roi(),
                    },
                1 => one_of! {
                "layer colour" => k.invoke_set_layer_color(r, q),
                "layer to" => k.invoke_move_layer_to(r, q),
                "sync slot" => k.invoke_set_sync_slot(r.clamp(0, 2)),
                "group" => k.invoke_group_selected(r),
                "new group" => k.invoke_new_group(word.clone()),
                "rename group" => k.invoke_rename_group(word.clone()),
                "delete group" => k.invoke_delete_group(),
                "load group" => k.invoke_load_group(),
                "to group" => k.invoke_add_to_group(r),
                "from group" => k.invoke_remove_from_group(r),
                "add layer" => k.invoke_add_layer(r),
                "add another" => k.invoke_add_layer(q),
                "remove layer" => k.invoke_remove_layer(r),
                "move layer" => k.invoke_move_layer(r, if on { 1 } else { -1 }),
                "visible" => k.invoke_set_visible(r, on),
                "opacity" => k.invoke_set_opacity(r, x),
                "even" => k.invoke_even_opacity(),
                "nudge" => k.invoke_nudge(r, q * 5),
                "blend" => k.invoke_set_blend(r, q),
                "layer zoom" => k.invoke_set_zoom(r, on),
                "draw" => k.invoke_select_tele_tool(self.tele_tool(r, q)),
                "colour" => k.set_tele_color(r.clamp(0, 3)),
                "drawing" => {
                    k.set_tele_text(word.clone());
                    k.invoke_canvas_pressed(x, y);
                    k.invoke_canvas_dragged(y, x);
                    k.invoke_canvas_released(y, x)
                },
                "undo drawing" => k.invoke_tele_undo(),
                "no drawings" => k.invoke_tele_clear(),
                "layout" => { k.set_layout(r.clamp(0, 4)); k.invoke_toggles_changed() },
                "shapes" => { b.set_compare(r.clamp(0, 10)); b.invoke_compare_picked() },
                "typed shapes" => {
                    b.set_compare(10);
                    b.set_compare_text(if on { "2:3".into() } else { word.clone() });
                    b.invoke_compare_typed()
                },
                "one shape" => { s.set_one_shape(i32::from(on)); s.invoke_changed() },
                "export shape" => {
                    b.set_export(r.clamp(0, 9));
                    b.set_export_size(q.clamp(0, 4));
                    b.invoke_export_picked()
                },
                "display" => {
                    k.set_pauses_enabled(on);
                    k.set_gate_lock(x > 0.5);
                    k.set_ghosts_enabled(y > 0.7);
                    k.set_solid_boats(x > 0.8);
                    k.set_show_line_gap(y > 0.5);
                    k.set_stabilize(x < 0.3);
                    k.set_wipe_enabled(y < 0.3);
                    k.set_wipe_pos(x);
                    k.set_loupe_enabled(on);
                    k.set_zoom_inset(!on);
                    k.invoke_toggles_changed()
                },
                "scrub comparison" => k.invoke_scrub(x),
                "step comparison" => k.invoke_step(r * 9),
                "shuttle comparison" => k.invoke_shuttle(r.min(1)),
                "play comparison" => k.invoke_toggle_play(),
                "zero" => k.invoke_go_zero(),
                "speed" => k.invoke_set_speed(r.clamp(0, 3)),
                "loop" => { k.set_loop_enabled(on); k.invoke_loop_toggled() },
                "loop mark" => k.invoke_loop_mark(on),
                "loop gate" => k.invoke_loop_gate(),
                "no loop" => k.invoke_loop_clear(),
                "range in" => k.invoke_export_mark_in(),
                "range out" => k.invoke_export_mark_out(),
                "no range" => k.invoke_export_clear_range(),
                "graph" => { k.set_graph_mode(r.clamp(0, 2)); k.set_graph_unit(i32::from(on)); k.invoke_graph_unit_changed() },
                "metric" => {
                    k.set_metric_a(r.max(0));
                    k.set_metric_b(q.max(0));
                    k.invoke_metric_layers_changed();
                    k.set_metric_kind(r.clamp(0, 2));
                    k.invoke_metric_kind_changed()
                },
                "quality" => if busy { k.invoke_compute_metrics() },
                "vmaf" => if busy && d.below(4) == 0 { k.invoke_run_vmaf() },
                "by sound" => if busy { k.invoke_sync_by_sound() },
                "not by sound" => k.invoke_undo_sound_sync(),
                "match" => if busy { k.set_match_banks(on); k.invoke_toggles_changed() },
                "worst" => k.invoke_next_worst(),
                "point at things" => k.invoke_start_marking(),
                "unmark" => k.invoke_unmark(),
                "stop pointing" => k.invoke_cancel_marking(),
                "done pointing" => k.invoke_finish_marking(),
                "forget points" => k.invoke_forget_marks(),
                    },
                _ => one_of! {
                "sort" => l.invoke_sort_by(r, on),
                "open row" => l.invoke_open_row(r),
                "filter" => {
                    l.set_filter_group(r.max(0));
                    l.set_filter_discipline(q.max(0));
                    l.set_filter_text(word.clone());
                    l.invoke_filters_changed()
                },
                    },
            }
        };
        format!("{done} {given}")
    }

    /// Three runs next to each other, whatever there is already.
    async fn three_runs(&self, dir: &Path) {
        let videos = ["a", "b", "c"].map(|v| dir.join(format!("{v}.mp4")));
        self.c.spawn(move |c| c.import_paths(videos.to_vec()));
        until("import", || self.project().sources.len() == 3).await;
        self.show_tab(0);
        self.cut(0, "Ann", [5, 20, 80]);
        self.cut(1, "Bea", [10, 40, 140]);
        self.cut(2, "Cy", [0, 30, 85]);
        self.show_tab(1);
        for i in 0..3 {
            self.ui.global::<CompareBridge>().invoke_add_layer(i);
        }
    }

    /// Which picture on the screen is not the one a new start gives.
    async fn stale_picture(&self) -> Option<String> {
        use crate::render::Renderer;
        let e = self.ui.global::<EditorBridge>();
        let k = self.ui.global::<CompareBridge>();
        e.invoke_shuttle(0);
        k.invoke_shuttle(0);
        // Shows the two next to each other.
        k.invoke_cancel_marking();
        let mut wrong = None;
        for _ in 0..40 {
            wait(50).await;
            let mut fresh = Renderer::new(crate::app::proxy_options(self.c.preview_index()));
            wrong = None;
            let tab = self.ui.global::<AppBridge>().get_current_tab();
            let st = self.c.state.borrow();
            if tab == 0
                && let Some(s) = st.editor.active.and_then(|id| st.project.source(id))
            {
                let at = st.editor.frame;
                let f = fresh
                    .editor_frame(s.id, &s.file_path, s.lens, at)
                    .expect("frame");
                let shown = e.get_frame().to_rgba8();
                if shown.is_none_or(|p| p.as_bytes() != f.pixels()) {
                    wrong = Some(format!("the editor shows another picture than {at}"));
                }
            }
            if tab == 1 {
                let (p, at) = (&st.project, st.compare.master);
                let opts = self.c.compare_opts();
                let spec = crate::app::compare::build_compare_frame(p, at, &opts).spec;
                type Buffer = slint::SharedPixelBuffer<slint::Rgba8Pixel>;
                let f = fresh.composite::<Buffer>(&spec).map(|f| f.pixels);
                let shown = k.get_frame().to_rgba8();
                let bytes = |p: Option<Buffer>| p.map(|p| p.as_bytes().to_vec());
                if bytes(shown) != bytes(f) {
                    wrong = Some(format!("the comparison shows another picture than {at}"));
                }
            }
            if wrong.is_none() {
                break;
            }
        }
        wrong
    }

    fn tool(&self, r: i32, q: i32) -> EditorTool {
        const ALL: [EditorTool; 10] = [
            EditorTool::Point,
            EditorTool::Line,
            EditorTool::SplitGate,
            EditorTool::WaterFeature,
            EditorTool::HullKeyFrame,
            EditorTool::StabilizationRoi,
            EditorTool::CalibTwoPoint,
            EditorTool::CalibPlane,
            EditorTool::Horizon,
            EditorTool::None,
        ];
        ALL[((r + 1) * 6 + q + 1) as usize % ALL.len()]
    }

    fn tele_tool(&self, r: i32, q: i32) -> TeleTool {
        const ALL: [TeleTool; 9] = [
            TeleTool::Line,
            TeleTool::Point,
            TeleTool::Arrow,
            TeleTool::Freehand,
            TeleTool::Circle,
            TeleTool::Protractor,
            TeleTool::Text,
            TeleTool::Measure,
            TeleTool::None,
        ];
        ALL[((r + 1) * 6 + q + 1) as usize % ALL.len()]
    }
}

/// What must hold for every project.
fn contradictions(p: &Project) -> Vec<String> {
    let mut found = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            found.push(what);
        }
    };
    let mut same = p.clone();
    check(same.repair() == 0, "marks that need repair".into());
    for c in &p.clips {
        let n = &c.name;
        let Some(s) = p.clip_source(c) else {
            check(false, format!("“{n}” has no video"));
            continue;
        };
        let last = s.total_frames.saturating_sub(1);
        check(
            c.is_valid(),
            format!(
                "“{n}”: {}–{}, sync {}",
                c.in_frame, c.out_frame, c.sync_frame
            ),
        );
        // A sync point of its own may be outside while In or Out is missing.
        let mut plain = c.clone();
        plain.extra_syncs = [None; 2];
        let was = plain.clone();
        plain.fit(last);
        let d = difference(&format!("{was:?}"), &format!("{plain:?}"));
        check(was == plain, format!("“{n}” goes on after its video{d}"));
        let numbers = c
            .hull_keys
            .iter()
            .flat_map(|k| [k.bow.x, k.bow.y, k.stern.x, k.stern.y]);
        check(
            numbers.into_iter().all(f32::is_finite),
            format!("“{n}”: a point is nowhere"),
        );
    }
    let known = |id: ClipId| p.clip(id).is_some();
    check(
        p.comparison.iter().all(|l| known(l.clip_id)),
        "a layer without its clip".into(),
    );
    check(
        p.groups.iter().all(|g| g.clips.iter().all(|c| known(*c))),
        "a group with a lost clip".into(),
    );
    check(
        p.annotations.iter().all(|a| a.clip.is_none_or(known)),
        "a drawing on a lost clip".into(),
    );
    check(
        p.comparison.iter().filter(|l| l.zoomed).count() < 2,
        "two zooms".into(),
    );
    found
}

/// Where two texts part.
fn difference(a: &str, b: &str) -> String {
    let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let around = |t: &str| {
        let bytes = &t.as_bytes()[at.saturating_sub(120).min(t.len())..(at + 120).min(t.len())];
        String::from_utf8_lossy(bytes).into_owned()
    };
    format!("\n  {}\n  {}", around(a), around(b))
}

#[test]
fn whatever_is_done_can_be_undone() {
    run_apart("any_order::playing", |dir| {
        video(&dir.join("a.mp4"), "320x180", 25, 4, 440)
            && video(&dir.join("b.mp4"), "320x180", 50, 3, 880)
            && video(&dir.join("c.mp4"), "180x320", 30, 3, 660)
    });
}

#[test]
#[ignore = "run by whatever_is_done_can_be_undone"]
fn playing() {
    play(|dir| async move { any_order_script(&dir).await });
}

async fn any_order_script(dir: &Path) {
    // SEEDS=7,8 STEPS=2000 plays other orders, BUSY=1 with work in the
    // background, and LOUD=1 says what is done.
    let given = env::var("SEEDS").ok();
    let seeds = given.as_deref().unwrap_or("1,2").split(',');
    let steps: usize = env::var("STEPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400);
    let app = start();
    app.ui.global::<SettingsBridge>().set_auto_proxies(false);
    let a = app.ui.global::<AppBridge>();
    let mut wrong: Vec<String> = Vec::new();
    for seed in seeds.filter_map(|s| s.parse::<u64>().ok()) {
        let busy = env::var("BUSY").is_ok() || given.is_none() && seed == 2;
        app.c.replace_project(Project::new(), None);
        app.three_runs(dir).await;
        wait(300).await;
        app.c.observe_history();
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut did: Vec<String> = Vec::new();
        for step in 0..steps {
            app.c.end_undo_step();
            let before = app.work();
            let a_note_was_open = app.ui.global::<NotesBridge>().get_writing() >= 0;
            let start = Instant::now();
            let what = app.do_something(&mut d, busy);
            if env::var("LOUD").is_ok() {
                println!("{seed}/{step} {what}");
            }
            let took = start.elapsed();
            app.c.end_undo_step();
            let after = app.work();
            did.push(what.clone());
            let mut tell = |problem: String| {
                // Each kind once.
                let kind: String = problem.chars().take(24).collect();
                if wrong.iter().any(|w| w.contains(&kind)) {
                    return;
                }
                let last = &did[did.len().saturating_sub(6)..];
                wrong.push(format!(
                    "seed {seed}, step {step}: {problem}\n  after {last:?}"
                ));
            };
            // Not in every test run: that computer may be busy with others.
            if given.is_some() && took > Duration::from_millis(400) {
                tell(format!("took {took:?}"));
            }
            // A note being written stays with what is left, a step of its own.
            let writing = a_note_was_open;
            let step_of_undo = what.starts_with("undo ") || what.starts_with("redo ");
            let quiet = a.get_jobs().row_count() == 0;
            if before != after
                && !step_of_undo
                && quiet
                && !writing
                && !what.starts_with("same project")
            {
                a.invoke_undo();
                app.c.observe_history();
                let back = app.work();
                if back != before {
                    let d = difference(&format!("{before:?}"), &format!("{back:?}"));
                    tell(format!("undo does not bring back what was there{d}"));
                }
                if !a.get_can_redo() {
                    tell("undo cannot be redone".into());
                }
                a.invoke_redo();
                app.c.observe_history();
                let again = app.work();
                if again != after {
                    let d = difference(&format!("{after:?}"), &format!("{again:?}"));
                    tell(format!("redo is something else{d}"));
                }
                let now = app.project();
                for c in contradictions(&now) {
                    tell(c);
                }
                let file = dir.join("round.json");
                now.save(&file).expect("save");
                let mut read = Project::load(&file).expect("load");
                read.sources.iter_mut().for_each(|s| s.relative_path = None);
                let mut now = now;
                now.sources.iter_mut().for_each(|s| s.relative_path = None);
                now.version = read.version;
                if read != now {
                    let d = difference(&format!("{now:?}"), &format!("{read:?}"));
                    tell(format!("the file holds something else{d}"));
                }
            }
            let there = app.work();
            let from = there.editing.and_then(|id| there.project.clip(id));
            if from.is_some_and(|c| Some(c.source_video_id) != there.video) {
                tell("the clip is shown in another video".into());
            }
            if !a.get_error().is_empty() {
                tell(format!("error: {}", a.get_error()));
                a.invoke_dismiss_error();
            }
            if step % 4 == 0 {
                wait(if busy { d.below(60) } else { 5 }).await;
            }
            if step % 150 == 149 {
                // What is on the screen is what comes of starting afresh.
                if let Some(what) = app.stale_picture().await {
                    let last = &did[did.len().saturating_sub(12)..];
                    wrong.push(format!(
                        "seed {seed}, step {step}: {what}\n  after {last:?}"
                    ));
                }
                if app.project().clips.len() < 2 {
                    app.three_runs(dir).await;
                }
            }
        }
        // All the way back and forth.
        app.c.end_undo_step();
        let last = app.work();
        let mut way = vec![last.clone()];
        while a.get_can_undo() && way.len() < 500 {
            a.invoke_undo();
            way.push(app.work());
        }
        let n = way.len() - 1;
        while let Some(was) = way.pop() {
            let now = app.work();
            if now != was {
                let d = difference(&format!("{was:?}"), &format!("{now:?}"));
                let left = way.len();
                wrong.push(format!(
                    "seed {seed}: redo ends elsewhere, {left} steps before the end{d}"
                ));
                break;
            }
            a.invoke_redo();
        }
        println!(
            "seed {seed}: {n} undo steps, {} clips",
            last.project.clips.len()
        );
    }
    app.c.state.borrow_mut().dirty = false;
    app.c.shutdown();
    app.ui.hide().expect("hide");
    let shown = wrong.iter().take(25).cloned().collect::<Vec<_>>();
    assert!(
        wrong.is_empty(),
        "{} problems\n{}",
        wrong.len(),
        shown.join("\n")
    );
}
