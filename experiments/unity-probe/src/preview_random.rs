// MT19937 with the integer seeding and 53-bit float sampling used by the Python preview.
pub(super) struct PreviewRandom {
    state: [u32; 624],
    index: usize,
}

impl PreviewRandom {
    pub(super) fn new(seed: u32) -> Self {
        let mut state = [0_u32; 624];
        state[0] = 19_650_218;
        for i in 1..624 {
            let previous = state[i - 1];
            state[i] = 1_812_433_253_u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(i as u32);
        }
        let mut i = 1;
        for (count, multiplier) in [(624, 1_664_525_u32), (623, 1_566_083_941)] {
            for _ in 0..count {
                let previous = state[i - 1];
                let mixed = state[i] ^ multiplier.wrapping_mul(previous ^ (previous >> 30));
                state[i] = if count == 624 {
                    mixed.wrapping_add(seed)
                } else {
                    mixed.wrapping_sub(i as u32)
                };
                i += 1;
                if i == 624 {
                    state[0] = state[623];
                    i = 1;
                }
            }
        }
        state[0] = 0x8000_0000;
        Self { state, index: 624 }
    }

    fn word(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let bits =
                    (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let odd = if bits & 1 != 0 { 0x9908_b0df } else { 0 };
                self.state[i] = self.state[(i + 397) % 624] ^ (bits >> 1) ^ odd;
            }
            self.index = 0;
        }
        let mut bits = self.state[self.index];
        self.index += 1;
        bits ^= bits >> 11;
        bits ^= (bits << 7) & 0x9d2c_5680;
        bits ^= (bits << 15) & 0xefc6_0000;
        bits ^ (bits >> 18)
    }

    pub(super) fn sample(&mut self) -> f64 {
        let high = u64::from(self.word() >> 5);
        let low = u64::from(self.word() >> 6);
        ((high << 26) | low) as f64 / (1_u64 << 53) as f64
    }

    pub(super) fn choose(&mut self, count: usize) -> Option<usize> {
        let count = u32::try_from(count).ok().filter(|&n| n > 0)?;
        let shift = count.leading_zeros();
        loop {
            let candidate = self.word() >> shift;
            if candidate < count {
                return Some(candidate as usize);
            }
        }
    }
}
