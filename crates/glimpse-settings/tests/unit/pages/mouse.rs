use super::*;

fn device(prop: &str, abs: &str) -> String {
    format!("N: Name=\"A device\"\nB: PROP={prop}\nB: EV=1b\nB: ABS={abs}\n")
}

#[test]
fn only_a_touchpad_shows_the_touchpad_tab() {
    let mouse = "N: Name=\"A mouse\"\nB: PROP=0\nB: EV=17\nB: REL=1943\n".to_owned();
    let screen = device("2", "273800000000003");
    let tablet = device("1", "1000003000003");
    let touchpad = device("5", "2e0800000000003");
    assert!(!has_touchpad(""));
    assert!(!has_touchpad(
        &[mouse.clone(), screen.clone(), tablet].join("\n")
    ));
    assert!(has_touchpad(&[mouse, touchpad, screen].join("\n")));
}
