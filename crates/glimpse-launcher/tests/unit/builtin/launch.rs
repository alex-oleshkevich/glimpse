use super::*;

#[test]
fn a_shell_line_is_quoted_and_its_percent_signs_doubled() {
    assert_eq!(
        exec_line("printf '%s' 50%"),
        "sh -c 'printf '\\''%%s'\\'' 50%%\nexec \"${SHELL:-sh}\"'"
    );
    assert_eq!(
        exec_line("sleep 5 &"),
        "sh -c 'sleep 5 &\nexec \"${SHELL:-sh}\"'"
    );
    assert_eq!(exec_line("ls # c"), "sh -c 'ls # c\nexec \"${SHELL:-sh}\"'");
}

#[test]
fn a_terminal_launch_passes_on_only_allowed_environment_names() {
    let environment = launch_context().environment();
    assert!(!environment.is_empty());
    assert!(environment.iter().all(|entry| {
        entry
            .to_str()
            .and_then(|entry| entry.split_once('='))
            .is_some_and(|(name, _)| glimpse_config::exec_env_name_allowed(name))
    }));
}

#[test]
fn a_shell_entry_runs_its_line_in_a_terminal() {
    let entry = shell_entry("ls").expect("an entry");
    assert!(entry.boolean("Terminal"));
    assert_eq!(
        entry.string("Exec").as_deref(),
        Some(exec_line("ls").as_str())
    );
}
