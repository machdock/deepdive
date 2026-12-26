//! Finds a chess board in a picture of the screen by its pattern of 8 by 8 squares in two colours, so that a square can be hit by its name.
//! Nothing is guessed here: the place of every square is worked out from the pattern.

/// Left, top and the length of one square, in pixels of the picture. `px` holds blue, green, red and one more byte per pixel.
pub fn find(px: &[u8], w: i32, h: i32) -> Option<(i32, i32, i32)> {
    let at = |x: i32, y: i32| { let i = ((y * w + x) * 4) as usize; [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32] };
    let (xs, ys) = (lines(&|a, b| at(a, b), w, h)?, lines(&|a, b| at(b, a), h, w)?);
    // Both ways must agree on the size of a square.
    let (x, y) = xs.iter().flat_map(|x| ys.iter().map(move |y| (*x, *y)))
        // A window lying over the board can leave only a thin strip free one way: few lines are enough there when very many agree the other way.
        .filter(|(x, y)| (x.1 - y.1).abs() <= 2 && (x.2.min(y.2) >= 6 || x.2.min(y.2) >= 2 && x.2.max(y.2) >= 20)).max_by_key(|(x, y)| x.2 + y.2)?;
    Some((x.0, y.0, (x.1 + y.1 + 1) / 2))
}

fn near(a: [i32; 3], b: [i32; 3], d: i32) -> bool { (0..3).all(|i| (a[i] - b[i]).abs() <= d) }

/// Along many lines: eight stretches of equal length in two colours taking turns. Gives start, length and how many lines agree, best first.
fn lines(at: &dyn Fn(i32, i32) -> [i32; 3], long: i32, across: i32) -> Option<Vec<(i32, i32, i32)>> {
    let mut votes: Vec<(i32, i32, i32)> = vec![];
    let mut line = 1;
    while line < across {
        // Stretches of one colour: where they start, how long they are, their colour.
        let mut runs: Vec<(i32, i32, [i32; 3])> = vec![];
        let (mut start, mut first) = (0, at(0, line));
        for x in 1..=long {
            if x == long || !near(at(x, line), first, 14) {
                if x - start >= 24 { runs.push((start, x - start, first)); }
                if x < long { start = x; first = at(x, line); }
            }
        }
        for i in 0..runs.len().saturating_sub(7) {
            let r = &runs[i..i + 8];
            let len = r[3].1;
            // The stretches must touch, apart from the thin lines of blurred pixels between squares.
            let fits = (36..=200).contains(&len) && r.iter().all(|q| (q.1 - len).abs() <= 3 + len / 20)
                && r.windows(2).all(|p| (p[1].0 - p[0].0 - len).abs() <= 3 && !near(p[0].2, p[1].2, 20))
                && (0..6).all(|k| near(r[k].2, r[k + 2].2, 22));
            if fits {
                let (x0, step) = (r[0].0, ((r[7].0 - r[0].0) as f32 / 7.0).round() as i32);
                match votes.iter_mut().find(|v| (v.0 - x0).abs() <= 3 && (v.1 - step).abs() <= 1) { Some(v) => v.2 += 1, None => votes.push((x0, step, 1)) }
            }
        }
        line += 2;
    }
    votes.retain(|v| v.2 >= 2);
    votes.sort_by_key(|v| -v.2);
    if votes.is_empty() { None } else { Some(votes) }
}

/// True when the dark pieces stand at the bottom, so the board is seen from black's side.
pub fn turned(px: &[u8], w: i32, board: (i32, i32, i32)) -> bool {
    let (x0, y0, s) = board;
    let at = |x: i32, y: i32| { let i = ((y * w + x) * 4) as usize; [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32] };
    // The two colours of the board. A square with another colour in its corner lies under something else, such as a window, and is left out.
    let grounds: Vec<[i32; 3]> = (0..64).map(|i| at(x0 + i % 8 * s + s / 10, y0 + i / 8 * s + s / 10)).collect();
    let most = |skip: Option<[i32; 3]>| grounds.iter().filter(|g| skip.is_none_or(|k| !near(**g, k, 20))).max_by_key(|g| grounds.iter().filter(|o| near(**o, **g, 5)).count()).copied();
    let Some(one) = most(None) else { return false };
    let two = most(Some(one)).unwrap_or(one);
    // A dimmed page has little contrast, so the limits follow the contrast of the board itself.
    let contrast = (0..3).map(|i| (one[i] - two[i]).abs()).max().unwrap_or(0);
    let (differs, margin) = ((contrast / 3).clamp(8, 40), (contrast / 4).clamp(6, 30));
    // How bright the things on the squares of a row are: only pixels that differ from the square's own colour count.
    let row = |r: i32| -> Option<i32> {
        let (mut sum, mut n) = (0i64, 0i64);
        for c in 0..8 {
            let (sx, sy) = (x0 + c * s, y0 + r * s);
            let ground = at(sx + s / 10, sy + s / 10);
            if !near(ground, one, 5) && !near(ground, two, 5) { continue }
            for y in (sy + s / 4..sy + s * 3 / 4).step_by(2) { for x in (sx + s / 4..sx + s * 3 / 4).step_by(2) {
                let p = at(x, y);
                if !near(p, ground, differs) { sum += (p[0] + p[1] + p[2]) as i64 / 3; n += 1; }
            } }
        }
        (n > (s * s / 16) as i64).then(|| (sum / n) as i32)
    };
    let (top, bottom): (Vec<i32>, Vec<i32>) = ((0..3).filter_map(row).collect(), (5..8).filter_map(row).collect());
    if top.is_empty() || bottom.is_empty() { return false }
    top.iter().sum::<i32>() / top.len() as i32 > bottom.iter().sum::<i32>() / bottom.len() as i32 + margin
}

/// The middle of a named square such as e4.
pub fn square(name: &str, board: (i32, i32, i32), turned: bool) -> Option<(i32, i32)> {
    let b = name.trim().as_bytes();
    if b.len() != 2 || !(b'a'..=b'h').contains(&b[0].to_ascii_lowercase()) || !(b'1'..=b'8').contains(&b[1]) { return None }
    let (f, r) = ((b[0].to_ascii_lowercase() - b'a') as i32, (b[1] - b'1') as i32);
    let (col, row) = if turned { (7 - f, r) } else { (f, 7 - r) };
    Some((board.0 + col * board.2 + board.2 / 2, board.1 + row * board.2 + board.2 / 2))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture(w: i32, h: i32, x0: i32, y0: i32, s: i32, dark_low: bool) -> Vec<u8> {
        let mut px = vec![40u8; (w * h * 4) as usize];
        for y in 0..h { for x in 0..w {
            let (c, r) = ((x - x0).div_euclid(s), (y - y0).div_euclid(s));
            if (0..8).contains(&c) && (0..8).contains(&r) && x >= x0 && y >= y0 {
                let mut v = if (c + r) % 2 == 0 { [208u8, 236, 235] } else { [82, 149, 115] };
                // A blob in the middle of the squares of the outer rows stands for a piece.
                let (dx, dy) = ((x - x0) % s - s / 2, (y - y0) % s - s / 2);
                if (r < 2 || r > 5) && dx * dx + dy * dy < s * s / 9 { v = if (r > 5) == dark_low { [30, 30, 30] } else { [245, 245, 245] }; }
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 3].copy_from_slice(&v);
            }
        } }
        px
    }
    #[test]
    fn finds_the_board() {
        for (x0, y0, s) in [(319, 107, 56), (700, 211, 91), (12, 5, 120)] {
            let px = picture(1920, 1080, x0, y0, s, false);
            let b = find(&px, 1920, 1080).expect("no board");
            assert!((b.0 - x0).abs() <= 2 && (b.1 - y0).abs() <= 2 && (b.2 - s).abs() <= 1, "{b:?} for {x0} {y0} {s}");
            assert!(!turned(&px, 1920, b));
            assert!(turned(&picture(1920, 1080, x0, y0, s, true), 1920, b));
        }
        assert!(find(&vec![40u8; 800 * 600 * 4], 800, 600).is_none());
    }
    #[test]
    fn names_squares() {
        assert_eq!(square("a1", (100, 100, 50), false), Some((125, 475)));
        assert_eq!(square("H8", (100, 100, 50), false), Some((475, 125)));
        assert_eq!(square("a1", (100, 100, 50), true), Some((475, 125)));
        assert_eq!(square("i9", (100, 100, 50), false), None);
    }
}
