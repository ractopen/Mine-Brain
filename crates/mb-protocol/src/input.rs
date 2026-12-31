//! Diff-based 20 Hz raw input controller (`key`, `mouse`, `look`) for per-instance Horizon control.

use crate::client::HorizonClient;
use crate::types::CtlResult;
use std::collections::BTreeSet;

/// Desired raw input state for a single 50 ms tick.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputState {
    pub keys: BTreeSet<&'static str>,
    pub mouse: BTreeSet<&'static str>,
    pub look: Option<(f64, f64)>,
}

impl InputState {
    pub fn key(mut self, k: &'static str) -> Self {
        self.keys.insert(k);
        self
    }

    pub fn mouse_btn(mut self, m: &'static str) -> Self {
        self.mouse.insert(m);
        self
    }

    pub fn with_look(mut self, yaw: f64, pitch: f64) -> Self {
        self.look = Some((yaw, pitch));
        self
    }
}

/// Computes minimal `down`/`up` key & mouse deltas per tick so held inputs stay smooth at 20 Hz.
#[derive(Debug, Default)]
pub struct InputController {
    active_keys: BTreeSet<&'static str>,
    active_mouse: BTreeSet<&'static str>,
}

impl InputController {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply `desired` input state, sending only changed `key`/`mouse` transitions and optional `look`.
    pub fn apply(&mut self, ctl: &dyn HorizonClient, desired: &InputState) -> CtlResult<()> {
        if let Some((yaw, pitch)) = desired.look {
            ctl.look(yaw, pitch)?;
        }
        let to_release: Vec<&'static str> = self
            .active_keys
            .difference(&desired.keys)
            .copied()
            .collect();
        for k in to_release {
            ctl.run_raw(&["key", k, "up"])?;
            self.active_keys.remove(k);
        }
        let to_press: Vec<&'static str> = desired
            .keys
            .difference(&self.active_keys)
            .copied()
            .collect();
        for k in to_press {
            ctl.run_raw(&["key", k, "down"])?;
            self.active_keys.insert(k);
        }

        let m_release: Vec<&'static str> = self
            .active_mouse
            .difference(&desired.mouse)
            .copied()
            .collect();
        for m in m_release {
            ctl.run_raw(&["mouse", m, "up"])?;
            self.active_mouse.remove(m);
        }
        let m_press: Vec<&'static str> = desired
            .mouse
            .difference(&self.active_mouse)
            .copied()
            .collect();
        for m in m_press {
            ctl.run_raw(&["mouse", m, "down"])?;
            self.active_mouse.insert(m);
        }
        Ok(())
    }

    /// True if any key or mouse button is currently held by the controller.
    pub fn has_active(&self) -> bool {
        !self.active_keys.is_empty() || !self.active_mouse.is_empty()
    }

    /// Release all currently held keys and mouse buttons.
    pub fn release_all(&mut self, ctl: &dyn HorizonClient) {
        for k in std::mem::take(&mut self.active_keys) {
            let _ = ctl.run_raw(&["key", k, "up"]);
        }
        for m in std::mem::take(&mut self.active_mouse) {
            let _ = ctl.run_raw(&["mouse", m, "up"]);
        }
    }
}

/// Compute Minecraft yaw/pitch from `cur` toward `target` with smooth human turn rate (`<= 28 deg/tick`)
/// and eye-level horizon pitch (`-12..=+15 deg`). Supports diagonal strafing (`w+a` / `w+d`).
pub fn steer_toward(
    cur: (f64, f64, f64),
    cur_yaw: f64,
    target: (f64, f64, f64),
    sprint: bool,
    jump: bool,
    sneak: bool,
) -> InputState {
    let dx = target.0 - cur.0;
    let dy = (target.1 - cur.1).clamp(-1.5, 2.5);
    let dz = target.2 - cur.2;
    let hdist = (dx * dx + dz * dz).sqrt().max(1e-6);
    let target_yaw = (-dx).atan2(dz).to_degrees();
    let pitch = (-dy.atan2(hdist.max(2.5))).to_degrees().clamp(-12.0, 15.0);

    let mut delta = (target_yaw - cur_yaw) % 360.0;
    if delta > 180.0 {
        delta -= 360.0;
    } else if delta < -180.0 {
        delta += 360.0;
    }
    let mut smooth_yaw = (cur_yaw + delta.clamp(-28.0, 28.0)).rem_euclid(360.0);
    if smooth_yaw > 180.0 {
        smooth_yaw -= 360.0;
    }

    let mut state = InputState::default().with_look(smooth_yaw, pitch);
    if delta.abs() <= 65.0 {
        state = state.key("w");
    }
    if delta > 15.0 && delta < 75.0 {
        state = state.key("d");
    } else if delta < -15.0 && delta > -75.0 {
        state = state.key("a");
    }
    if sprint && !sneak {
        state = state.key("ctrl");
    }
    if jump {
        state = state.key("space");
    }
    if sneak {
        state = state.key("shift");
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::MockClient;

    #[test]
    fn diff_controller_only_emits_changes() {
        let mock = MockClient::default();
        let mut ctrl = InputController::new();
        let s1 = InputState::default().key("w").key("ctrl");
        ctrl.apply(&mock, &s1).expect("apply s1");
        let cmds1 = mock.recorded_commands();
        assert_eq!(cmds1, vec!["key ctrl down", "key w down"]);

        // Re-applying identical state emits zero commands.
        ctrl.apply(&mock, &s1).expect("apply s1 again");
        assert_eq!(mock.recorded_commands().len(), 2);

        // Switching to w+d releases ctrl and presses d.
        let s2 = InputState::default().key("w").key("d");
        ctrl.apply(&mock, &s2).expect("apply s2");
        let cmds2 = mock.recorded_commands();
        assert_eq!(&cmds2[2..], &["key ctrl up", "key d down"]);

        ctrl.release_all(&mock);
        let cmds3 = mock.recorded_commands();
        assert_eq!(&cmds3[4..], &["key d up", "key w up"]);
    }

    #[test]
    fn steer_toward_adds_diagonal_strafe_for_angled_targets() {
        let st = steer_toward((0.0, 64.0, 0.0), 0.0, (-5.0, 64.0, 10.0), true, true, false);
        assert!(st.keys.contains("w"));
        assert!(st.keys.contains("d"));
        assert!(st.keys.contains("ctrl"));
        assert!(st.keys.contains("space"));
    }

    #[test]
    fn steer_toward_keeps_moving_during_medium_turns() {
        // Target at +60 deg yaw (target (-sqrt(3), 0, 1) -> yaw = 60 deg from yaw 0).
        let st = steer_toward(
            (0.0, 64.0, 0.0),
            0.0,
            (-17.32, 64.0, 10.0),
            false,
            false,
            false,
        );
        assert!(st.keys.contains("w"));
        assert!(st.keys.contains("d"));
        let (yaw, _) = st.look.expect("look");
        assert!((yaw - 28.0).abs() < 0.01);

        let mock = MockClient::default();
        let mut ctrl = InputController::new();
        assert!(!ctrl.has_active());
        ctrl.apply(&mock, &InputState::default().key("w"))
            .expect("apply");
        assert!(ctrl.has_active());
        ctrl.release_all(&mock);
        assert!(!ctrl.has_active());
    }
}
