use crate::model::{Layout, Window, WindowSelection};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn valid(self) -> bool {
        self.w > 0
            && self.h > 0
            && self.x.checked_add(self.w).is_some()
            && self.y.checked_add(self.h).is_some()
    }
    pub fn contains(self, p: [i32; 2]) -> bool {
        p[0] >= self.x
            && p[1] >= self.y
            && i64::from(p[0]) < i64::from(self.x) + i64::from(self.w)
            && i64::from(p[1]) < i64::from(self.y) + i64::from(self.h)
    }
    pub fn clamp(self, area: Rect) -> Rect {
        let w = self.w.max(1).min(area.w.max(1));
        let h = self.h.max(1).min(area.h.max(1));
        Rect {
            x: self.x.clamp(
                area.x,
                area.x.saturating_add(area.w.saturating_sub(w).max(0)),
            ),
            y: self.y.clamp(
                area.y,
                area.y.saturating_add(area.h.saturating_sub(h).max(0)),
            ),
            w,
            h,
        }
    }
}
pub fn near_cursor(area: Rect, cursor: [i32; 2], size: [i32; 2], center: bool) -> Rect {
    Rect {
        x: cursor[0].saturating_sub(if center { size[0] / 2 } else { 0 }),
        y: cursor[1].saturating_sub(if center { size[1] / 2 } else { 0 }),
        w: size[0],
        h: size[1],
    }
    .clamp(area)
}
pub fn transfer(rect: Rect, from: Rect, to: Rect) -> Rect {
    if !from.valid() || !to.valid() {
        return rect;
    }
    let sx = f64::from(to.w) / f64::from(from.w);
    let sy = f64::from(to.h) / f64::from(from.h);
    Rect {
        x: to
            .x
            .saturating_add(((f64::from(rect.x) - f64::from(from.x)) * sx).round() as i32),
        y: to
            .y
            .saturating_add(((f64::from(rect.y) - f64::from(from.y)) * sy).round() as i32),
        w: (f64::from(rect.w) * sx).round() as i32,
        h: (f64::from(rect.h) * sy).round() as i32,
    }
    .clamp(to)
}
pub fn cells(area: Rect, layout: &Layout, n: usize, gap: i32, padding: i32) -> Result<Vec<Rect>> {
    ensure!(
        area.valid()
            && (1..=64).contains(&n)
            && gap >= 0
            && padding >= 0
            && gap <= 200
            && padding <= 200,
        "Invalid geometry"
    );
    let (cols, rows) = match *layout {
        Layout::Columns(c) => (c, n.div_ceil(c.max(1))),
        Layout::Rows(r) => (n.div_ceil(r.max(1)), r),
        Layout::Grid { columns, rows } => (columns, rows),
        Layout::Auto => {
            let c = (n as f64).sqrt().ceil() as usize;
            (c, n.div_ceil(c))
        }
    };
    ensure!(
        cols > 0 && rows > 0 && cols <= 64 && rows <= 64 && cols * rows >= n,
        "Insufficient grid cells"
    );
    let (c, r) = (cols as i32, rows as i32);
    let w = i64::from(area.w) - 2 * i64::from(padding) - i64::from(c - 1) * i64::from(gap);
    let h = i64::from(area.h) - 2 * i64::from(padding) - i64::from(r - 1) * i64::from(gap);
    ensure!(
        w >= i64::from(c) && h >= i64::from(r),
        "Layout cannot fit work area"
    );
    let split = |i: i32, size: i64, count: i32| (i64::from(i) * size / i64::from(count)) as i32;
    Ok((0..n)
        .map(|i| {
            let x = (i % cols) as i32;
            let y = (i / cols) as i32;
            Rect {
                x: area.x + padding + x * gap + split(x, w, c),
                y: area.y + padding + y * gap + split(y, h, r),
                w: split(x + 1, w, c) - split(x, w, c),
                h: split(y + 1, h, r) - split(y, h, r),
            }
        })
        .collect())
}
pub fn select(
    windows: &[Window],
    selection: &WindowSelection,
    display: Option<&str>,
) -> Vec<Window> {
    let needle = selection.executable_filter.to_lowercase();
    windows
        .iter()
        .filter(|w| {
            (selection.include_minimized || !w.minimized)
                && (needle.is_empty() || w.executable.to_lowercase().contains(&needle))
                && display.is_none_or(|d| d == w.display)
        })
        .take(selection.count)
        .cloned()
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_and_oversize() {
        let a = Rect {
            x: -1920,
            y: -100,
            w: 1920,
            h: 1040,
        };
        for p in [[-4000, -500], [-1, -500], [-4000, 3000], [-1, 3000]] {
            let r = near_cursor(a, p, [5000, 5000], true);
            assert_eq!(r, a);
            let r = near_cursor(a, p, [500, 300], true);
            assert!(a.contains([r.x, r.y]));
            assert!(a.contains([r.x + r.w - 1, r.y + r.h - 1]));
        }
    }
    #[test]
    fn grids() {
        let a = Rect {
            x: -1000,
            y: 0,
            w: 1000,
            h: 901,
        };
        for n in [2, 3, 4, 6, 8, 10] {
            let rs = cells(a, &Layout::Auto, n, 8, 4).unwrap();
            assert_eq!(rs.len(), n);
            for r in rs {
                assert!(a.contains([r.x, r.y]));
                assert!(a.contains([r.x + r.w - 1, r.y + r.h - 1]));
            }
        }
    }
    #[test]
    fn portrait_transfer() {
        let a = Rect {
            x: -1000,
            y: 0,
            w: 1000,
            h: 500,
        };
        let b = Rect {
            x: 0,
            y: -500,
            w: 800,
            h: 1200,
        };
        assert_eq!(transfer(a, a, b), b);
    }
}

#[cfg(test)]
mod audit_geometry {
    use super::*;
    #[test]
    fn layout_cells_never_overlap() {
        let area = Rect {
            x: -1920,
            y: -1080,
            w: 1920,
            h: 1080,
        };
        for n in 1..=64 {
            let cells = cells(area, &Layout::Auto, n, 7, 9).unwrap();
            for (i, a) in cells.iter().enumerate() {
                assert!(area.contains([a.x, a.y]));
                assert!(area.contains([a.x + a.w - 1, a.y + a.h - 1]));
                for b in &cells[i + 1..] {
                    assert!(
                        a.x + a.w <= b.x
                            || b.x + b.w <= a.x
                            || a.y + a.h <= b.y
                            || b.y + b.h <= a.y
                    );
                }
            }
        }
    }
    #[test]
    fn invalid_and_extreme_geometry() {
        assert!(cells(
            Rect {
                x: i32::MAX,
                y: 0,
                w: 100,
                h: 100
            },
            &Layout::Auto,
            1,
            0,
            0
        )
        .is_err());
        assert!(cells(
            Rect {
                x: 0,
                y: 0,
                w: 10,
                h: 10
            },
            &Layout::Grid {
                columns: 2,
                rows: 2
            },
            4,
            10,
            10
        )
        .is_err());
        assert!(cells(
            Rect {
                x: 0,
                y: 0,
                w: i32::MAX,
                h: i32::MAX
            },
            &Layout::Auto,
            64,
            0,
            0
        )
        .is_ok());
    }
}
