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
