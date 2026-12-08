use stackrinse_core::recovery::reconcile;
use std::io::Write;
include!("../../src/managed/fixture.rs");

const VAULT: &str = "quarantine";
const SOURCE_BYTES: &[u8] = b"def fixture_value():\n    return 403\n";

impl Fixture {
    fn create() -> Result<Self> {
        let owner = match std::env::var_os("STACKRINSE_STAGE10_TEST_PARENT")
            .or_else(|| std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT"))
        {
            Some(volume) => tempfile::tempdir_in(volume)?,
            None => tempfile::tempdir()?,
        };
        let root = owner.path().canonicalize()?;
        let vault = root.join(VAULT);
        Self::provision(root, vault, Some(owner), SOURCE_BYTES)
    }

    fn vault_selection(&self, path: &Path) -> Result<bool> {
        path.strip_prefix(&self.root)?;
        let pins = Ancestors::open(path)?;
        for directory in &pins.0 {
            if identity(directory)? == self.registration.vault {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn execute_with_progress(
        &self,
        approval: Approved<Plan>,
        after_intent: impl FnOnce(),
        after_move: impl FnOnce(),
        observer: impl FnMut(&Progress),
    ) -> Result<Vec<Progress>> {
        self.execute_with_gate(approval, after_intent, after_move, observer, || true)
    }

    fn execute(
        &self,
        approval: Approved<Plan>,
        after_intent: impl FnOnce(),
        after_move: impl FnOnce(),
    ) -> Result<Vec<Progress>> {
        self.execute_with_progress(approval, after_intent, after_move, |_| {})
    }
}

#[path = "generated_cases.rs"]
mod cases;
