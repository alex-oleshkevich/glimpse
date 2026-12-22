use anyhow::Context as _;

use super::{AlreadyRunning, NoLayerShell, code};

#[test]
fn each_failure_maps_to_its_exit_code_through_context() {
    let running = Err::<(), _>(anyhow::Error::new(AlreadyRunning))
        .context("cannot own the launcher name")
        .expect_err("failed");
    assert_eq!(code(&running), 4);
    assert_eq!(code(&anyhow::Error::new(NoLayerShell)), 5);
    assert_eq!(code(&anyhow::anyhow!("other")), 1);
}
