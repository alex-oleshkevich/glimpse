use super::*;

fn opened(compositor: cli::Compositor) -> (Rc<Compositor>, relm4::Receiver<Output>) {
    let (output, toasts) = relm4::channel();
    (Compositor::sample(compositor, &output), toasts)
}

#[test]
fn the_state_of_the_provider_decides_what_a_page_says() {
    let link = |name: &str, supported, unavailable: Option<&str>| {
        Link {
            name: name.to_owned(),
            unavailable: unavailable.map(str::to_owned),
            ..Link::default()
        }
        .reading(supported)
    };
    assert_eq!(link("", false, Some(PENDING)), Reading::Waiting);
    assert_eq!(link("", false, None), Reading::Waiting);
    assert_eq!(link("niri", true, Some("gone")), Reading::Missing);
    assert_eq!(link("niri", true, None), Reading::Ready);
    let other = Reading::Unsupported("hyprland".to_owned());
    assert_eq!(link("hyprland", false, None), other);

    let (compositor, _toasts) = opened(cli::Compositor::Hyprland);
    let wanted = Some(("Not available on Hyprland yet".to_owned(), false));
    assert_eq!(compositor.notice(), wanted);
    assert!(!compositor.ready());

    let (compositor, _toasts) = opened(cli::Compositor::Niri);
    assert_eq!(compositor.notice(), None);
    compositor.state.borrow_mut().settings.included = false;
    assert!(!compositor.ready());
    assert!(compositor.notice().is_some_and(|(_, set_up)| set_up));
    compositor.state.borrow_mut().reading = Reading::Broken;
    assert!(compositor.notice().is_some_and(|(_, set_up)| !set_up));
    compositor.state.borrow_mut().reading = link("niri", false, None);
    assert_eq!(compositor.notice(), Some((outdated(), false)));
}

#[test]
fn displays_say_why_they_cannot_be_changed_or_kept() {
    let (compositor, _toasts) = opened(cli::Compositor::Niri);
    let notice = || compositor.outputs_notice();
    let until_logout = "Display changes last until you log out";
    assert_eq!(notice().as_deref(), Some(until_logout));
    compositor.state.borrow_mut().outputs_included = Some(true);
    assert_eq!(notice(), None);
    compositor.state.borrow_mut().link.layout = false;
    assert_eq!(notice(), Some(outdated()));
    compositor.state.borrow_mut().link.unavailable = Some(PENDING.to_owned());
    assert_eq!(notice(), None);
}

#[test]
fn a_change_shows_at_once_and_reset_brings_the_old_value_back() {
    let (compositor, _toasts) = opened(cli::Compositor::Niri);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    compositor.connect_changed(move |compositor| {
        log.borrow_mut()
            .push(compositor.value(setting::MOUSE_SPEED));
        compositor.set(setting::MOUSE_SPEED, Some(Setting::Number(9.0)));
    });
    let half = Some(Setting::Number(0.5));
    compositor.set(setting::MOUSE_SPEED, half.clone());
    compositor.set(setting::MOUSE_SPEED, half.clone());
    assert!(compositor.changed(setting::MOUSE_SPEED));
    compositor.set(setting::MOUSE_SPEED, None);
    assert!(!compositor.changed(setting::MOUSE_SPEED));
    let still = Some(Setting::Number(0.0));
    assert_eq!(*seen.borrow(), [still.clone(), half, still]);
}

#[test]
fn a_value_on_its_way_is_shown_instead_of_the_one_in_force() {
    let (compositor, _toasts) = opened(cli::Compositor::Niri);
    let number = |number| Some(Setting::Number(number));
    let ask = |sent, queued| {
        let state = &mut *compositor.state.borrow_mut();
        state.sent = SettingChanges::from([(setting::MOUSE_SPEED.to_owned(), sent)]);
        state.queued = SettingChanges::new();
        if let Some(queued) = queued {
            state.queued.insert(setting::MOUSE_SPEED.to_owned(), queued);
        }
    };
    ask(number(0.3), None);
    assert_eq!(compositor.value(setting::MOUSE_SPEED), number(0.3));
    ask(number(0.3), Some(number(0.4)));
    assert_eq!(compositor.value(setting::MOUSE_SPEED), number(0.4));
    ask(None, None);
    assert_eq!(compositor.value(setting::MOUSE_SPEED), number(0.0));
    assert!(!compositor.asked(setting::MOUSE_SPEED, &number(0.0)));
    assert!(compositor.asked(setting::MOUSE_SPEED, &None));
}
