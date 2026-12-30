//! Where the gauge sits: five fixed places, or anywhere, by the menu or pulled with the mouse, freely or along a grid.
//!
//! "Anywhere" is kept as a share of the room that is left beside and above the gauge, not in pixels: 0 is the left (top)
//! edge, all of it the right (bottom) edge. So it never leaves the screen, whatever its size and the screen's.

/// The menu's places, in the order of the saved number.
pub const PLACES: [&str; 6] = ["bottom right", "bottom centre", "bottom left", "top right", "top left", "anywhere"];
pub const ANYWHERE: u32 = 5;

/// The share is kept in tenths of a percent.
pub const ALL: u32 = 1000;
/// The menu's grids, and the step of each in tenths of a percent. Without one, the menu still moves it half a percent.
pub const GRIDS: [&str; 4] = ["off", "2%", "5%", "10%"];
const STEPS: [u32; 4] = [5, 20, 50, 100];

pub fn step(grid: u32) -> u32 {
    STEPS[(grid as usize).min(STEPS.len() - 1)]
}

/// The nearest line of the grid (any place without one).
pub fn snap(v: u32, grid: u32) -> u32 {
    let v = v.min(ALL);
    if grid == 0 { v } else { (v + step(grid) / 2) / step(grid) * step(grid) }
}

/// The next line, to the right (down) or back.
pub fn next(v: u32, grid: u32, forward: bool) -> u32 {
    let s = step(grid);
    if forward { ((v / s + 1) * s).min(ALL) } else { (v.div_ceil(s) * s).saturating_sub(s) }
}

/// The gauge's top left corner in a window of this size. `edges`: how far the five places stay from the
/// sides and the bottom, and from the top.
pub fn corner(place: u32, share: [u32; 2], window: [i32; 2], gauge: [i32; 2], edges: [i32; 2]) -> [i32; 2] {
    let room = [0, 1].map(|i| (window[i] - gauge[i]).max(0));
    if place == ANYWHERE {
        return [0, 1].map(|i| (i64::from(room[i]) * i64::from(share[i].min(ALL)) / i64::from(ALL)) as i32);
    }
    let x = match place {
        2 | 4 => edges[0],
        1 => room[0] / 2,
        _ => window[0] - gauge[0] - edges[0],
    };
    let y = if place >= 3 { edges[1] } else { window[1] - gauge[1] - edges[0] };
    [x, y]
}

/// Pulled there: the shares for a top left corner, on the grid.
pub fn pulled(at: [i32; 2], window: [i32; 2], gauge: [i32; 2], grid: u32) -> [u32; 2] {
    [0, 1].map(|i| {
        let room = (window[i] - gauge[i]).max(1);
        let share = (i64::from(at[i].clamp(0, room)) * i64::from(ALL) + i64::from(room) / 2) / i64::from(room);
        snap(share as u32, grid)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [i32; 2] = [3440, 1440];
    const GAUGE: [i32; 2] = [330, 128];

    #[test]
    fn a_gauge_anywhere_never_leaves_the_screen() {
        for size in [GAUGE, [900, 700], [4000, 2000]] {
            for share in [0, 1, 333, 999, 1000, 5000] {
                let [x, y] = corner(ANYWHERE, [share; 2], SCREEN, size, [28, 160]);
                assert!(x >= 0 && y >= 0 && x + size[0] <= SCREEN[0].max(size[0]) && y + size[1] <= SCREEN[1].max(size[1]), "{size:?} {share}: {x} {y}");
            }
        }
    }

    #[test]
    fn the_five_places_are_where_they_were() {
        let at = |place| corner(place, [0; 2], SCREEN, GAUGE, [28, 160]);
        assert_eq!([0, 1, 2, 3, 4].map(at), [[3082, 1284], [1555, 1284], [28, 1284], [3082, 160], [28, 160]]);
    }

    #[test]
    fn it_stays_where_the_mouse_let_it_go() {
        for at in [[0, 0], [700, 333], [3110, 1312]] {
            let share = pulled(at, SCREEN, GAUGE, 0);
            let got = corner(ANYWHERE, share, SCREEN, GAUGE, [28, 160]);
            assert!((got[0] - at[0]).abs() <= 4 && (got[1] - at[1]).abs() <= 2, "{at:?} {got:?}");
        }
        assert_eq!(pulled([-500, 9000], SCREEN, GAUGE, 0), [0, ALL], "past an edge is at the edge");
    }

    #[test]
    fn a_grid_has_lines_at_both_edges_and_in_the_middle() {
        for grid in 1..GRIDS.len() as u32 {
            assert_eq!(ALL % step(grid), 0);
            assert_eq!(snap(495, grid), 500);
            assert_eq!(pulled([1545, 655], SCREEN, GAUGE, grid), [500, 500]);
            assert_eq!((next(980, grid, true), next(3, grid, false)), (1000, 0));
        }
        assert_eq!((next(430, 2, true), next(430, 2, false)), (450, 400), "from between two lines onto the next one");
        assert_eq!((next(400, 2, true), next(400, 2, false)), (450, 350));
        assert_eq!((next(430, 0, true), next(430, 0, false)), (435, 425));
    }
}
