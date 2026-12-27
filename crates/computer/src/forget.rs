//! Forgetting a person in computer control: what was done, and why control was handed over.

use chausar_kernel::forget::scrub_table;
use chausar_kernel::{Forget, Kept, Result, Tx};

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let (ws, values) = (Some(f.workspace_id.as_str()), f.values());
    scrub_table(tx, "computer_actions", "id", &["action", "outcome"], ws, &values)?;
    scrub_table(tx, "computer_control", "id", &["reason"], ws, &values)?;
    Ok(vec![])
}
