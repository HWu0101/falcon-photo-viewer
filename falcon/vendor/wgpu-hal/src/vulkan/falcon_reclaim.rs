// Falcon patch: size each Vulkan encoder's free list from its own completed resets.

/// Keep upstream's allocation batch and round the retention target to whole batches.
pub(super) const ALLOCATION_GRANULARITY: u32 = 16;
/// A busy reset protects its capacity through the next 63 resets of this pool.
const RECENT_DEMAND_RESETS: usize = 64;
/// Spare capacity covers 25% growth, or one batch for small workloads.
const HEADROOM_DIVISOR: usize = 4;
/// Separate costly driver releases by four full demand windows.
const RECLAIM_COOLDOWN_RESETS: usize = 256;

fn target(demand: usize) -> usize {
    let batch = ALLOCATION_GRANULARITY as usize;
    let spare = batch.max(demand.div_ceil(HEADROOM_DIVISOR));
    // Demand is a length of a Vec of Vulkan handles. Adding headroom and rounding
    // cannot overflow usize even at that Vec's maximum representable capacity.
    (demand + spare).next_multiple_of(batch)
}

pub(super) struct PoolDemand {
    recent: [usize; RECENT_DEMAND_RESETS],
    next: usize,
    cooldown: usize,
}

impl PoolDemand {
    pub(super) fn new() -> Self {
        Self {
            recent: [0; RECENT_DEMAND_RESETS],
            next: 0,
            cooldown: 0,
        }
    }

    /// Called once at retirement. Only handles actually on the free list can be returned.
    pub(super) fn surplus(&mut self, demand: usize, free: usize) -> usize {
        self.recent[self.next] = demand;
        self.next = (self.next + 1) % RECENT_DEMAND_RESETS;
        self.cooldown = self.cooldown.saturating_sub(1);

        // The current demand is part of the window. At steady load this comparison
        // avoids scanning any history or asking the driver to give back memory.
        if self.cooldown != 0 || free <= target(demand) {
            return 0;
        }
        let peak = self.recent.iter().copied().max().unwrap_or(0);
        let surplus = free.saturating_sub(target(peak));
        if surplus != 0 {
            self.cooldown = RECLAIM_COOLDOWN_RESETS;
        }
        surplus
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_ages_out_on_the_sixty_fourth_quiet_retirement() {
        let mut pool = PoolDemand::new();
        assert_eq!(pool.surplus(460, 464), 0);
        for _ in 1..64 {
            assert_eq!(pool.surplus(20, 464), 0);
        }
        assert_eq!(pool.surplus(20, 464), 416);
        // Even when the cooldown has elapsed, the retained 48 cover ordinary demand.
        for _ in 0..512 {
            assert_eq!(pool.surplus(20, 48), 0);
        }
    }

    #[test]
    fn steady_and_alternating_pools_keep_their_own_working_set() {
        let mut ordinary = PoolDemand::new();
        let mut alternating = PoolDemand::new();
        for _ in 0..320 {
            assert_eq!(ordinary.surplus(20, 32), 0);
            assert_eq!(alternating.surplus(460, 464), 0);
            assert_eq!(alternating.surplus(20, 464), 0);
        }
        // Let one busy pool go quiet while the other still needs the buffers.
        for _ in 0..62 {
            assert_eq!(alternating.surplus(20, 464), 0);
            assert_eq!(ordinary.surplus(460, 464), 0);
        }
        assert_eq!(alternating.surplus(20, 464), 416);
        assert_eq!(ordinary.surplus(20, 464), 0);
    }

    #[test]
    fn another_burst_can_regrow_but_releases_are_256_resets_apart() {
        let mut pool = PoolDemand::new();
        assert_eq!(pool.surplus(460, 464), 0);
        for _ in 1..64 {
            assert_eq!(pool.surplus(20, 464), 0);
        }
        assert_eq!(pool.surplus(20, 464), 416);
        assert_eq!(pool.surplus(460, 464), 0);
        for _ in 2..256 {
            assert_eq!(pool.surplus(20, 464), 0);
        }
        assert_eq!(pool.surplus(20, 464), 416);
    }

    #[test]
    fn one_batch_or_a_quarter_is_spare_rounded_up_to_the_batch() {
        for (demand, retained) in [(0, 16), (16, 32), (17, 48), (64, 80), (65, 96), (460, 576)] {
            assert_eq!(target(demand), retained);
        }
        let mut pool = PoolDemand::new();
        // A failed begin/end may leave an owned handle outside the free list.
        assert_eq!(pool.surplus(20, 63), 15);
    }
}
