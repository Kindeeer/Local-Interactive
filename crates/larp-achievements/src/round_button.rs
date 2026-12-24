//! The round button in a pad's middle, as the game's prompts show buttons: a
//! light ball with the pad's sign on it. Drawn here, by curves.

use crate::paint::{Canvas, Rgb};
use crate::welcome::edge;

/// From a point along curves (each two points that draw it, and its end), in
/// the ball's radius from its middle.
type Shape = ((f32, f32), &'static [[f32; 6]]);

/// Xbox's: what of the ball is light, the cross between; the first of the
/// three is at the left too, mirrored.
const BALL: &[Shape] = &[
    (
        (0.3, -0.44),
        &[
            [0.62, -0.06, 0.9, 0.42, 0.8, 0.6],
            [0.8, 0.6, 0.8, 0.6, 0.8, 0.6],
            [0.942, 0.41, 1.013, 0.175, 0.998, -0.062],
            [0.983, -0.299, 0.885, -0.524, 0.719, -0.695],
            [0.6, -0.74, 0.45, -0.6, 0.3, -0.44],
        ],
    ),
    (
        (0.62, 0.785),
        &[
            [0.72, 0.5, 0.3, 0.02, 0.0, -0.22],
            [-0.3, 0.02, -0.72, 0.5, -0.62, 0.785],
            [-0.62, 0.785, -0.62, 0.785, -0.62, 0.785],
            [-0.443, 0.924, -0.225, 1.0, 0.0, 1.0],
            [0.225, 1.0, 0.443, 0.924, 0.62, 0.785],
        ],
    ),
    (
        (-0.52, -0.854),
        &[
            [-0.52, -0.854, -0.52, -0.854, -0.52, -0.854],
            [-0.363, -0.95, -0.183, -1.0, 0.0, -1.0],
            [0.183, -1.0, 0.363, -0.95, 0.52, -0.854],
            [0.34, -0.9, 0.12, -0.76, 0.0, -0.68],
            [-0.12, -0.76, -0.34, -0.9, -0.52, -0.854],
        ],
    ),
];

/// PlayStation's: the standing letter, and both sides of the one that lies.
const LETTERS: &[Shape] = &[
    (
        (-0.2, -0.7),
        &[
            [-0.2, -0.7, -0.2, 0.62, -0.2, 0.62],
            [-0.2, 0.62, 0.1, 0.72, 0.1, 0.72],
            [0.1, 0.72, 0.1, -0.36, 0.1, -0.36],
            [0.1, -0.45, 0.23, -0.42, 0.23, -0.31],
            [0.23, -0.31, 0.23, 0.12, 0.23, 0.12],
            [0.42, 0.2, 0.57, 0.1, 0.57, -0.13],
            [0.57, -0.4, 0.45, -0.5, 0.21, -0.58],
            [0.08, -0.62, -0.08, -0.67, -0.2, -0.7],
        ],
    ),
    (
        (0.17, 0.25),
        &[
            [0.35, 0.18, 0.62, 0.19, 0.74, 0.28],
            [0.83, 0.35, 0.74, 0.42, 0.62, 0.46],
            [0.62, 0.46, 0.17, 0.62, 0.17, 0.62],
            [0.17, 0.62, 0.17, 0.45, 0.17, 0.45],
            [0.17, 0.45, 0.5, 0.335, 0.5, 0.335],
            [0.58, 0.3, 0.47, 0.265, 0.38, 0.295],
            [0.38, 0.295, 0.17, 0.37, 0.17, 0.37],
        ],
    ),
    (
        (-0.27, 0.09),
        &[
            [-0.27, 0.09, -0.62, 0.215, -0.62, 0.215],
            [-0.82, 0.29, -0.8, 0.38, -0.66, 0.42],
            [-0.52, 0.465, -0.4, 0.47, -0.27, 0.45],
            [-0.27, 0.45, -0.27, 0.32, -0.27, 0.32],
            [-0.27, 0.32, -0.38, 0.355, -0.38, 0.355],
            [-0.47, 0.38, -0.58, 0.35, -0.49, 0.31],
            [-0.49, 0.31, -0.27, 0.23, -0.27, 0.23],
        ],
    ),
];

/// `r` big, its middle at `(cx, cy)`; PlayStation's with `playstation`.
pub(crate) fn draw(
    c: &mut Canvas,
    playstation: bool,
    (cx, cy): (f32, f32),
    r: f32,
    light: Rgb,
    dark: Rgb,
) {
    if playstation {
        c.disc(cx, cy, r, light);
    }
    let mut shapes = |of: &[Shape], side: f32, rgb: Rgb| {
        for &(from, curves) in of {
            let at = |x: f32, y: f32| (cx + side * x * r, cy + y * r);
            c.polygon(&edge(from, curves, at), rgb);
        }
    };
    if playstation {
        shapes(LETTERS, 1.0, dark);
    } else {
        shapes(BALL, 1.0, light);
        shapes(&BALL[..1], -1.0, light);
    }
}
