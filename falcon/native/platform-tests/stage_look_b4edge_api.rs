//! B4 (`stage_look_b4edge.rs`): the lane's calls that differ between the commit before the change and after it, in a
//! file of their own, so the lane draws its reference frames on that commit with this file in its reference form
//! (`agent_scratch/b4row/api_ref.rs`).

use super::stage_look_edge::EdgeRun;
use falcon_ui::MainWindow;

/// The bars with no photo under them: the whole-bar fall, the only way the soft edge draws them (nothing to set).
pub fn bars(_edge: &EdgeRun, _ui: &MainWindow) {}

/// How many times the strips' pass ran.
pub fn near_passes(edge: &EdgeRun) -> Option<u64> {
    Some(edge.edge.borrow().near_passes)
}
