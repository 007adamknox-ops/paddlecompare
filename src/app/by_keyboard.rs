//! Test: the shared controls and dialogs worked with the keyboard alone.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

slint::slint! {
    #[edition = "1.19"]
    import { ToolButton } from "../../ui/widgets/tool_bar.slint";
    import { TabStrip } from "../../ui/widgets/tab_strip.slint";
    import { Dialog } from "../../ui/widgets/dialog.slint";
    import { PlayerKeys } from "../../ui/widgets/keys.slint";
    import { Button } from "std-widgets.slint";

    export component Controls inherits Window {
        in-out property <bool> asking;
        callback did(string);
        width: 600px;
        height: 400px;
        PlayerKeys {
            toggle-play => { root.did("play"); }
            VerticalLayout {
                ToolButton { text: "One"; clicked => { root.did("one"); } }
                ToolButton { text: "Off"; enabled: false; clicked => { root.did("off"); } }
                TabStrip { tabs: ["A", "B"]; selected(i) => { root.did("tab " + i); } }
            }
        }
        if root.asking: Dialog {
            title: "Sure?";
            accepted => { root.did("yes"); }
            cancelled => { root.did("cancel"); }
            Button { text: "No"; clicked => { root.did("no"); } }
            Button { text: "Yes"; clicked => { root.did("yes button"); } }
        }
    }
}

slint::slint! {
    #[edition = "1.19"]
    import { NameEdit } from "../../ui/editor/rows.slint";

    export component Names inherits Window {
        in property <int> opened;
        callback renamed(string);
        public function edit() { field.focus(); }
        public function leave() { view.focus(); }
        width: 300px;
        height: 100px;
        VerticalLayout {
            field := NameEdit { text: "Gate 1"; owner: root.opened; renamed(t) => { root.renamed(t); } }
            view := FocusScope { }
        }
    }
}

/// Presses the keys one after the other; what they did.
fn press(ui: &Controls, did: &Rc<RefCell<Vec<String>>>, keys: &[SharedString]) -> Vec<String> {
    did.borrow_mut().clear();
    for key in keys {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text: key.clone() });
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
    }
    did.borrow().clone()
}

#[test]
fn buttons_tabs_and_dialogs_work_from_the_keyboard() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = Controls::new().expect("window");
    let did = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&did);
    ui.on_did(move |what| log.borrow_mut().push(what.to_string()));
    ui.show().expect("show");
    ui.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    let (tab, back) = (
        SharedString::from(Key::Tab),
        SharedString::from(Key::Backtab),
    );
    let (enter, esc, space) = (
        SharedString::from(Key::Return),
        SharedString::from(Key::Escape),
        SharedString::from(" "),
    );
    let press = |keys: &[&SharedString]| {
        press(
            &ui,
            &did,
            &keys.iter().map(|k| (*k).clone()).collect::<Vec<_>>(),
        )
    };

    // Space plays until Tab moves to a control; disabled ones are passed over.
    assert_eq!(press(&[&space]), ["play"]);
    assert_eq!(press(&[&tab, &space, &enter]), ["one", "one"]);
    assert_eq!(press(&[&tab, &space, &tab, &enter]), ["tab 0", "tab 1"]);

    // A dialog takes the keyboard, and nothing reaches what is under it.
    ui.set_asking(true);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
    assert_eq!(press(&[&enter]), ["yes"]);
    assert_eq!(press(&[&esc]), ["cancel"]);
    assert_eq!(press(&[&"x".into(), &space]), [""; 0]);
    assert_eq!(press(&[&tab, &space, &tab, &space]), ["no", "yes button"]);
    // Enter on a button is that button, not the main one.
    assert_eq!(press(&[&back, &enter]), ["no"]);
    // Round and round, never out of the dialog.
    for key in [&tab, &back] {
        let all: Vec<_> = (0..12).flat_map(|_| press(&[key, &space])).collect();
        assert!(
            all.iter().any(|d| d == "no") && all.iter().any(|d| d == "yes button"),
            "{all:?}"
        );
        assert!(
            all.iter().all(|d| d == "no" || d == "yes button"),
            "{all:?}"
        );
    }
    ui.hide().expect("hide");
}

#[test]
fn a_new_name_is_kept_without_enter() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = Names::new().expect("window");
    let names = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&names);
    ui.on_renamed(move |t| log.borrow_mut().push(t.to_string()));
    ui.show().expect("show");
    ui.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    let rest = || i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
    let type_key = |text: SharedString| {
        ui.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        ui.window()
            .dispatch_event(WindowEvent::KeyReleased { text });
        rest();
    };
    // Looked at only; then changed, once by clicking elsewhere and once with
    // Enter; then changed when another clip is opened by that click.
    for (typed, enter, other_clip, told) in [
        ("", false, false, 0),
        ("a", false, false, 1),
        ("b", true, false, 2),
        ("c", false, true, 2),
    ] {
        ui.invoke_edit();
        rest();
        if !typed.is_empty() {
            type_key(typed.into());
        }
        if enter {
            type_key(Key::Return.into());
        }
        ui.set_opened(i32::from(other_clip));
        ui.invoke_leave();
        rest();
        assert_eq!(names.borrow().len(), told, "{typed}: {names:?}");
    }
    let names = names.borrow();
    assert!(
        names[0].contains('a') && names[1].contains('b'),
        "{names:?}"
    );
    ui.hide().expect("hide");
}

/// Clicks all over the window with the mouse; what that did.
#[test]
fn dialogs_work_with_the_mouse() {
    use slint::LogicalPosition;
    use slint::platform::PointerEventButton;

    i_slint_backend_testing::init_no_event_loop();
    let ui = Controls::new().expect("window");
    let did = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&did);
    ui.on_did(move |what| log.borrow_mut().push(what.to_string()));
    ui.show().expect("show");
    ui.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    let click_everywhere = || {
        did.borrow_mut().clear();
        for (x, y) in (0..40).flat_map(|y| (0..20).map(move |x| (x, y))) {
            let position = LogicalPosition::new(x as f32 * 30.0 + 5.0, y as f32 * 10.0 + 5.0);
            let button = PointerEventButton::Left;
            for event in [
                WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button },
                WindowEvent::PointerReleased { position, button },
            ] {
                ui.window().dispatch_event(event);
            }
            i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
        }
        let mut all = did.borrow().clone();
        all.sort();
        all.dedup();
        all
    };
    assert_eq!(click_everywhere(), ["one", "tab 0", "tab 1"]);
    // Its own buttons work, and nothing under it does.
    ui.set_asking(true);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(20));
    assert_eq!(click_everywhere(), ["no", "yes button"]);
    ui.hide().expect("hide");
}
