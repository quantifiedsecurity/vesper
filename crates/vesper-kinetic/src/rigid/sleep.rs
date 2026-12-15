//! Sleeping islands.
//!
//! An island is a connected component of dynamic bodies under this tick's
//! contact manifolds and joints (static bodies and the ground do not join
//! islands). After each step a dynamic body whose speed and spin stay below
//! the thresholds counts one more quiet tick; when every body of an island
//! has been quiet for [`SleepConfig::ticks`] ticks, the whole island falls
//! asleep and its velocities are zeroed. A sleeping body is not integrated,
//! and constraints between sleeping (or static) bodies are not solved.
//!
//! Collision between two sleeping bodies is deferred: at the start of a
//! step, any island that holds an awake body wakes completely, the deferred
//! pairs it now reaches are collided, and this repeats until no island
//! wakes, so a disturbance propagates through a resting pile in one tick.
//! Every pass visits bodies and pairs in index order: sleeping is as
//! deterministic as the rest of the world. Sleep state is part of
//! [`RigidWorld::hash`] when sleeping is enabled.

use super::{RigidError, RigidWorld, dot};

#[cfg(vesper_port)]
#[derive(Debug)]
pub(super) struct SleepScratch {
    is_dyn: Vec<u8>,
    quiet: Vec<u8>,
    edge_a: Vec<u32>,
    edge_b: Vec<u32>,
    island_awake: Vec<u8>,
    asleep: Vec<u8>,
}

#[cfg(vesper_port)]
impl SleepScratch {
    pub(super) fn new(n: usize) -> Self {
        Self {
            is_dyn: vec![0; n],
            quiet: vec![0; n],
            edge_a: Vec::new(),
            edge_b: Vec::new(),
            island_awake: vec![0; n],
            asleep: vec![0; n],
        }
    }
}

/// When bodies fall asleep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SleepConfig {
    /// Speed below which a body is quiet (m/s).
    pub linear_threshold: f32,
    /// Spin below which a body is quiet (rad/s).
    pub angular_threshold: f32,
    /// Quiet ticks before an island sleeps (at least 1).
    pub ticks: u32,
}

impl Default for SleepConfig {
    fn default() -> Self {
        Self {
            linear_threshold: 0.05,
            angular_threshold: 0.05,
            ticks: 30,
        }
    }
}

impl RigidWorld {
    /// Enable (or with `None` disable) sleeping. Enabling starts every body
    /// awake with no quiet ticks; disabling wakes every body.
    pub fn set_sleeping(&mut self, config: Option<SleepConfig>) -> Result<(), RigidError> {
        if let Some(c) = config {
            let ok = |v: f32| v.is_finite() && v >= 0.0;
            if !(ok(c.linear_threshold) && ok(c.angular_threshold)) || c.ticks == 0 {
                return Err(RigidError::InvalidConfig(
                    "sleep thresholds must be finite and >= 0, ticks >= 1",
                ));
            }
        }
        self.sleep = config;
        self.asleep.fill(false);
        self.sleep_ticks.fill(0);
        Ok(())
    }

    /// Whether body `i` is asleep (`false` when sleeping is off).
    pub fn is_asleep(&self, i: usize) -> bool {
        self.sleep.is_some() && self.asleep.get(i).copied().unwrap_or(false)
    }

    /// Number of bodies asleep.
    pub fn sleeping_count(&self) -> usize {
        if self.sleep.is_none() {
            return 0;
        }
        self.asleep.iter().filter(|a| **a).count()
    }

    /// Wake body `i` (no effect when sleeping is off or `i` is out of
    /// range). Its island wakes at the next step.
    pub fn wake(&mut self, i: usize) {
        if let (Some(a), Some(t)) = (self.asleep.get_mut(i), self.sleep_ticks.get_mut(i)) {
            *a = false;
            *t = 0;
        }
    }

    #[cfg(vesper_port)]
    fn fill_sleep_inputs(&mut self, check_quiet: Option<(f32, f32)>) {
        let n = self.bodies.len();
        self.sleep_scratch.is_dyn.resize(n, 0);
        self.sleep_scratch.island_awake.resize(n, 0);
        self.sleep_scratch.asleep.resize(n, 0);
        if check_quiet.is_some() {
            self.sleep_scratch.quiet.resize(n, 0);
        }
        for i in 0..n {
            let s = &self.bodies[i];
            let dyn_body = s.inv_mass > 0.0;
            self.sleep_scratch.is_dyn[i] = u8::from(dyn_body);
            self.sleep_scratch.asleep[i] = u8::from(self.asleep[i]);
            if let Some((lin2, ang2)) = check_quiet {
                self.sleep_scratch.quiet[i] = u8::from(
                    dyn_body && !self.asleep[i] && dot(s.v, s.v) < lin2 && dot(s.w, s.w) < ang2,
                );
            }
        }
        self.sleep_scratch.edge_a.clear();
        self.sleep_scratch.edge_b.clear();
        for m in &self.manifolds {
            if let Some(b) = m.b {
                let a = m.a;
                if self.bodies[a as usize].inv_mass > 0.0 && self.bodies[b as usize].inv_mass > 0.0
                {
                    self.sleep_scratch.edge_a.push(a);
                    self.sleep_scratch.edge_b.push(b);
                }
            }
        }
        for js in &self.joints {
            let j = &js.joint;
            if let Some(b) = j.b {
                let a = j.a;
                if self.bodies[a as usize].inv_mass > 0.0 && self.bodies[b as usize].inv_mass > 0.0
                {
                    self.sleep_scratch.edge_a.push(a);
                    self.sleep_scratch.edge_b.push(b);
                }
            }
        }
    }

    /// Wake every island that holds an awake body, colliding the deferred
    /// pairs that woken bodies reach, until nothing more wakes.
    #[cfg(vesper_port)]
    pub(super) fn wake_islands(&mut self) -> Result<(), RigidError> {
        let n = self.bodies.len();
        loop {
            self.fill_sleep_inputs(None);
            let woke = crate::port::rigid_wake_island_pass(
                &self.sleep_scratch.is_dyn,
                &self.sleep_scratch.edge_a,
                &self.sleep_scratch.edge_b,
                &mut self.island,
                &mut self.sleep_scratch.island_awake,
                &mut self.sleep_scratch.asleep,
                &mut self.sleep_ticks,
            );
            for i in 0..n {
                self.asleep[i] = self.sleep_scratch.asleep[i] != 0;
            }
            if !woke {
                return Ok(());
            }
            // Collide deferred pairs that now involve an awake body, in
            // broadphase order.
            let mut kept = 0;
            for k in 0..self.deferred.len() {
                let pair = self.deferred[k];
                let (a, b) = self.pairs[pair as usize];
                if self.active(a) || self.active(b) {
                    self.pair_manifold(a as usize, b as usize)?;
                } else {
                    self.deferred[kept] = pair;
                    kept += 1;
                }
            }
            self.deferred.truncate(kept);
        }
    }

    /// After a successful step: count quiet ticks and put quiet islands to
    /// sleep.
    #[cfg(vesper_port)]
    pub(super) fn update_sleep(&mut self) {
        let Some(cfg) = self.sleep else {
            return;
        };
        let lin2 = cfg.linear_threshold * cfg.linear_threshold;
        let ang2 = cfg.angular_threshold * cfg.angular_threshold;
        self.fill_sleep_inputs(Some((lin2, ang2)));
        crate::port::rigid_update_sleep_pass(
            &self.sleep_scratch.is_dyn,
            &self.sleep_scratch.quiet,
            &self.sleep_scratch.edge_a,
            &self.sleep_scratch.edge_b,
            cfg.ticks,
            &mut self.island,
            &mut self.sleep_scratch.island_awake,
            &mut self.sleep_scratch.asleep,
            &mut self.sleep_ticks,
        );
        for i in 0..self.bodies.len() {
            if self.sleep_scratch.asleep[i] != 0 && !self.asleep[i] {
                self.asleep[i] = true;
                self.bodies[i].v = [0.0; 3];
                self.bodies[i].w = [0.0; 3];
            }
        }
    }
}
