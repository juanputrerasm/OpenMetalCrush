//! The ground boxes' cover test, ported from OpenMTM2 `src/game/ground-boxes.js` (`createCoverTest`, with
//! `groundBoxGrids`' step and base): whether a point is under a ground box, for the echo under cover
//! (game/sound-model.js `echoTaps`) and the rain on the roof. The Advanced camera also reads the upper layer for bridge decks.

/// A level's ground-box layers as the cover test reads them.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverTest {
    ra0: Vec<u16>,
    ra1: Vec<u16>,
    wide: bool,
    step_ft: f64,
    base_ft: f64,
    cells: usize,
}

impl CoverTest {
    /// From the lower and upper layers (`ra0`, `ra1`: bytes, or 16-bit little-endian pairs when `depth` is 16), the
    /// version 6 step and base (None: MTM's 2 ft from 0) and the world's cells. None for a level without ground boxes.
    pub fn new(ra0: Option<&[u8]>, ra1: Option<&[u8]>, v6: Option<(u8, f64, f64)>, cells: usize) -> Option<CoverTest> {
        let (ra0, ra1) = (ra0?, ra1?);
        let wide = v6.is_some_and(|(depth, _, _)| depth == 16);
        let read = |b: &[u8]| -> Vec<u16> {
            if wide {
                b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect()
            } else {
                b.iter().map(|&v| v as u16).collect()
            }
        };
        let (ra0, ra1) = (read(ra0), read(ra1));
        if !ra0.iter().zip(&ra1).any(|(a, b)| a != b) {
            return None;
        }
        let (step_ft, base_ft) = match v6 {
            Some((depth, step, base)) if depth > 0 && step > 0.0 => (step, base),
            _ => (2.0, 0.0),
        };
        Some(CoverTest { ra0, ra1, wide, step_ft, base_ft, cells: cells.max(1) })
    }

    fn cell(&self, x: f64, z: f64) -> usize {
        let mask = self.cells as i64 - 1;
        let c = |v: f64| (((v * 256.0).trunc() as i64) >> 13) & mask;
        (c(z) * self.cells as i64 + c(x)) as usize
    }

    /// Ignore overhead decks when the truck is driving under a crossing.
    pub fn deck_below(&self, x: f64, z: f64, ceiling: f64) -> Option<f64> {
        let i = self.cell(x, z);
        let (&lo, &hi) = (self.ra0.get(i)?, self.ra1.get(i)?);
        let top = self.base_ft + hi as f64 * self.step_ft;
        (hi > lo && top <= ceiling).then_some(top)
    }

    /// The top of the ground box in the cell at (x, z), or None where there is none.
    pub fn top_at(&self, x: f64, z: f64) -> Option<f64> {
        let i = self.cell(x, z);
        let (&lo, &hi) = (self.ra0.get(i)?, self.ra1.get(i)?);
        (lo != hi).then_some(self.base_ft + hi as f64 * self.step_ft)
    }

    /// Whether the point (game feet) is under a ground box.
    pub fn covered(&self, x: f64, y: f64, z: f64) -> bool {
        let i = self.cell(x, z);
        let (Some(&lo), Some(&hi)) = (self.ra0.get(i), self.ra1.get(i)) else { return false };
        if self.wide {
            return lo != hi && y < self.base_ft + lo as f64 * self.step_ft;
        }
        (((y * 256.0).trunc() as i64) / 4) < ((lo as i64) << 7)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_a_box_and_beside_it() {
        let mut ra0 = vec![0u8; 256 * 256];
        let ra1 = {
            let mut v = vec![0u8; 256 * 256];
            v[0] = 10;
            v
        };
        ra0[0] = 5;
        let c = CoverTest::new(Some(&ra0), Some(&ra1), None, 256).unwrap();
        // The cell at the origin: its underside at 5 x 2 ft.
        assert_eq!(c.deck_below(4.0, 4.0, 20.0), Some(20.0));
        assert_eq!(c.deck_below(4.0, 4.0, 9.0), None);
        assert_eq!(c.deck_below(40.0, 4.0, 25.0), None);
        assert!(c.covered(4.0, 9.0, 4.0));
        assert!(!c.covered(4.0, 11.0, 4.0));
        assert!(!c.covered(40.0, 0.0, 4.0));
        assert!(CoverTest::new(Some(&[0u8; 4]), Some(&[0u8; 4]), None, 2).is_none());
    }
}
