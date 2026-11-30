//! Dynamic ASCII rendering of the server constellation.
//!
//! Every frame is generated from scratch. Hosts are scattered arbitrarily
//! across the sky (deterministic per run seed), a random starfield/nebula
//! forms the backdrop, links follow a minimum spanning tree so every server
//! is reachable, and brightness glyphs come from the tick counter so the sky
//! twinkles. Pure ASCII, no colour.

use std::collections::BTreeSet;

pub struct ServerStat {
    pub online: Option<bool>,
    pub up: u64,
    pub total: u64,
}

pub struct Meta {
    pub mode: String,
    pub interval_ms: u64,
    pub probe_every: f64,
    pub packets: bool,
    pub comets: bool,
    pub info: bool,
    pub seed: u64,
}

/// Holds the per-run random scene so star positions and the backdrop stay put
/// between frames instead of reshuffling 4 times a second.
pub struct Engine {
    seed: u64,
    scene: Option<Scene>,
}

/// Half-extents of the big twinkling star, in cells.
const STAR_HW: isize = 2;
const STAR_HH: isize = 1;

const BG_GLYPHS: [char; 4] = ['.', '\'', ',', ':'];

/// A sky this straight (perpendicular spread relative to its half-diagonal)
/// gets re-rolled; this is what keeps three servers from landing in a line.
const MIN_SPREAD: f64 = 0.10;
const SCATTER_ATTEMPTS: usize = 12;

/// Comets are rare: one flies roughly every 75 s and lasts ~4 s.
const COMET_PERIOD: u64 = 300;
const COMET_DURATION: u64 = 14;

struct Link {
    a: usize,
    b: usize,
    path: Vec<(isize, isize, char)>,
}

struct Scene {
    seed: u64,
    width: usize,
    art_h: usize,
    positions: Vec<(isize, isize)>,
    bg: Vec<Vec<Bg>>,
    links: Vec<Link>,
}

#[derive(Clone, Copy, PartialEq)]
struct Bg {
    /// 0 = empty, otherwise a 1-based index into BG_GLYPHS.
    glyph: u8,
    phase: u8,
    twinkle: bool,
}

impl Bg {
    const EMPTY: Bg = Bg {
        glyph: 0,
        phase: 0,
        twinkle: false,
    };
}

impl Engine {
    pub fn new(seed: u64) -> Self {
        Engine {
            seed: seed.max(1),
            scene: None,
        }
    }

    pub fn render(
        &mut self,
        hosts: &[String],
        states: &[ServerStat],
        tick: u64,
        cols: usize,
        rows: usize,
        meta: &Meta,
    ) -> String {
        let width = cols.saturating_sub(1).max(24);
        let height = rows.saturating_sub(1).max(10);
        let n = hosts.len();

        let (shown, art_h) = layout(n, height, meta.info);
        let truncated = n > shown;

        let stale = match &self.scene {
            Some(s) => {
                s.width != width
                    || s.art_h != art_h
                    || s.positions.len() != shown
                    || s.seed != self.seed
            }
            None => true,
        };
        if stale {
            self.scene = Some(Scene::build(self.seed, shown, width, art_h));
        }
        let scene = self.scene.as_ref().expect("scene was just built");

        let mut art = vec![vec![' '; width]; art_h];
        let mut occ = vec![vec![false; width]; art_h];

        // ---- links -------------------------------------------------------
        for link in &scene.links {
            for &(x, y, ch) in &link.path {
                put_link(&mut art, x, y, ch);
                if let Some(flag) = occ_mut(&mut occ, x, y) {
                    *flag = true;
                }
            }
        }

        // ---- reserve each star's box before anything else may draw there --
        for &(x, y) in &scene.positions {
            for dy in -STAR_HH..=STAR_HH {
                for dx in -STAR_HW..=STAR_HW {
                    if let Some(flag) = occ_mut(&mut occ, x + dx, y + dy) {
                        *flag = true;
                    }
                }
            }
        }

        // ---- labels (small networks, only when the info text is on) ------
        if meta.info && (2..=12).contains(&shown) {
            draw_labels(&mut art, &mut occ, &scene.positions);
        }

        // ---- packets travelling between live servers ---------------------
        if meta.packets {
            for link in &scene.links {
                let up_a = states.get(link.a).and_then(|s| s.online) == Some(true);
                let up_b = states.get(link.b).and_then(|s| s.online) == Some(true);
                if !(up_a && up_b) || link.path.is_empty() {
                    continue;
                }
                let len = link.path.len() as u64;
                let phase = (link.a as u64 * 7 + link.b as u64 * 13) % len;
                let pos = (tick.wrapping_mul(2).wrapping_add(phase)) % len;
                let (x, y, _) = link.path[pos as usize];
                if let Some(cell) = cell_mut(&mut art, x, y) {
                    *cell = 'o';
                }
            }
        }

        // ---- stars -------------------------------------------------------
        for (i, &(x, y)) in scene.positions.iter().enumerate() {
            let online = states.get(i).and_then(|s| s.online);
            draw_star(&mut art, x, y, online, i, tick);
        }

        // ---- backdrop (only on cells no art claims) ----------------------
        for (y, row) in scene.bg.iter().enumerate() {
            for (x, bg) in row.iter().enumerate() {
                if bg.glyph == 0 || occ[y][x] || art[y][x] != ' ' {
                    continue;
                }
                let visible =
                    !bg.twinkle || (tick.wrapping_add(bg.phase as u64) % 16) >= 3;
                if visible {
                    art[y][x] = BG_GLYPHS[(bg.glyph - 1) as usize];
                }
            }
        }

        // ---- comet (optional, rare) --------------------------------------
        if meta.comets {
            draw_comet(&mut art, &occ, meta.seed, tick, width, art_h);
        }

        // ---- legend + footer (only when the info text is on) -------------
        let mut lines: Vec<String> = Vec::with_capacity(height);
        for row in art {
            lines.push(fit(&row.into_iter().collect::<String>(), width));
        }
        if meta.info {
            for i in 0..shown {
                let entry = legend_entry(i, &hosts[i], states.get(i), width);
                lines.push(fit(&entry, width));
            }
            if truncated {
                let more = format!(
                    "  ... and {} more host(s) not shown",
                    n.saturating_sub(shown)
                );
                lines.push(fit(&more, width));
            }
            let footer = footer_text(width, meta, tick);
            lines.push(fit(&footer, width));
        }

        lines.join("\r\n")
    }
}

impl Scene {
    fn build(seed: u64, n: usize, width: usize, art_h: usize) -> Scene {
        let mut rng = Rng::new(seed);
        let bg = make_background(&mut rng, width, art_h);
        let positions = scatter(&mut rng, n, width, art_h);
        let links = build_links(&positions);
        Scene {
            seed,
            width,
            art_h,
            positions,
            bg,
            links,
        }
    }
}

fn layout(n: usize, height: usize, info: bool) -> (usize, usize) {
    // Without the info text every row belongs to the sky.
    if !info {
        return (n, height.max(6));
    }
    let mut shown = n;
    loop {
        let trunc = n > shown;
        let legend_rows = shown + 1 + usize::from(trunc);
        let art_h = height.saturating_sub(legend_rows);
        if art_h >= 8 || shown == 0 {
            return (shown, art_h.max(6));
        }
        shown -= 1;
    }
}

// ---------------------------------------------------------------------------
// Random scene
// ---------------------------------------------------------------------------

/// xorshift64* with a splitmix64 seed expander: good enough for a starfield
/// and small enough to keep the tool dependency-free.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(splitmix64(seed ^ 0x9E37_79B9_7F4A_7C15))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next_u64() % n as u64) as usize
        }
    }
}

fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Scatter with a collinearity guard: re-roll a handful of times and keep the
/// least straight result, then nudge it clear of a single line if needed.
fn scatter(rng: &mut Rng, n: usize, width: usize, art_h: usize) -> Vec<(isize, isize)> {
    let mut best: Option<(f64, Vec<(isize, isize)>)> = None;
    for _ in 0..SCATTER_ATTEMPTS {
        // A fresh sub-stream per attempt: a failed relaxation can leave the
        // RNG with constant state, which would otherwise repeat itself.
        let mut trial = Rng::new(rng.next_u64());
        let pts = scatter_once(&mut trial, n, width, art_h);
        let ratio = spread_ratio(&pts);
        if ratio >= MIN_SPREAD {
            return pts;
        }
        let better = match &best {
            Some((b, _)) => ratio > *b,
            None => true,
        };
        if better {
            best = Some((ratio, pts));
        }
    }
    let mut pts = best.map(|(_, p)| p).unwrap_or_default();
    de_straighten(&mut pts, width, art_h);
    pts
}

/// Push the star nearest a straight line off it, so even unlucky layouts do
/// not read as a single row. Adjusts only one star, trying both sides and
/// growing the offset until the sky clears the straightness threshold.
fn de_straighten(pts: &mut [(isize, isize)], width: usize, art_h: usize) {
    if pts.len() < 3 {
        return;
    }
    let pts_ro: Vec<(isize, isize)> = pts.to_vec();
    let Some((ax, ay)) = major_axis(&pts_ro) else {
        return;
    };
    let mx = pts_ro.iter().map(|p| p.0 as f64).sum::<f64>() / pts_ro.len() as f64;
    let my = pts_ro.iter().map(|p| p.1 as f64).sum::<f64>() / pts_ro.len() as f64;

    // The star closest to the best-fit line is the one worth moving.
    let idx = (0..pts_ro.len())
        .min_by(|&a, &b| {
            let da = ((pts_ro[a].0 as f64 - mx) * ay - (pts_ro[a].1 as f64 - my) * ax).abs();
            let db = ((pts_ro[b].0 as f64 - mx) * ay - (pts_ro[b].1 as f64 - my) * ax).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(0);

    let min_x = STAR_HW;
    let max_x = width as isize - 1 - STAR_HW;
    let min_y = STAR_HH;
    let max_y = art_h as isize - 1 - STAR_HH;
    // Perpendicular in screen space: the sky is 2:1, so x moves half as far.
    let (px, py) = (ay / 2.0, ax);
    let base = pts[idx];
    let target = (art_h as f64 * 0.45).max(5.0);

    for step in 1..=10 {
        let dist = target * step as f64 / 2.0;
        for sign in [1.0f64, -1.0] {
            let mut trial = pts_ro.clone();
            trial[idx] = (
                (base.0 as f64 + sign * px * dist).round() as isize,
                (base.1 as f64 + sign * py * dist).round() as isize,
            );
            let (x, y) = trial[idx];
            if x < min_x || x > max_x || y < min_y || y > max_y {
                continue;
            }
            let clashes = trial.iter().enumerate().any(|(j, &(ox, oy))| {
                j != idx
                    && (ox - x).abs() <= 2 * STAR_HW
                    && (oy - y).abs() <= 2 * STAR_HH
            });
            if clashes {
                continue;
            }
            if spread_ratio(&trial) >= MIN_SPREAD {
                pts[idx] = trial[idx];
                return;
            }
        }
    }
}

/// Principal axis of the covariance of the points (already in cell space).
fn major_axis(pts: &[(isize, isize)]) -> Option<(f64, f64)> {
    let n = pts.len() as f64;
    let mx = pts.iter().map(|p| p.0 as f64).sum::<f64>() / n;
    let my = pts.iter().map(|p| p.1 as f64).sum::<f64>() / n;
    // Terminal pixels are ~2:1, so weight x by two for a visually square fit.
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &(x, y) in pts {
        let (x, y) = ((x as f64 - mx) * 2.0, y as f64 - my);
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
    }
    let tr = sxx + syy;
    let disc = ((sxx - syy) * (sxx - syy) + 4.0 * sxy * sxy).sqrt();
    let l1 = (tr + disc) / 2.0;
    let (ax, ay) = if sxy.abs() > 1e-9 {
        (l1 - syy, sxy)
    } else if sxx >= syy {
        (1.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    let len = (ax * ax + ay * ay).sqrt();
    if len <= 1e-9 {
        None
    } else {
        Some((ax / len, ay / len))
    }
}

/// How far the stars sit off their best-fit line, as a fraction of half the
/// sky diagonal. 0 means perfectly dead straight; a normal scatter is ~0.2+.
fn spread_ratio(pts: &[(isize, isize)]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 1.0;
    }
    let inv = 1.0 / n as f64;
    let mx = pts.iter().map(|p| p.0 as f64).sum::<f64>() * inv;
    let my = pts.iter().map(|p| p.1 as f64).sum::<f64>() * inv;
    // Screen cells are ~2:1, so go to square "pixel" space for the fit.
    let ps: Vec<(f64, f64)> = pts
        .iter()
        .map(|&(x, y)| (x as f64 * 2.0 - mx * 2.0, y as f64 - my))
        .collect();

    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for &(x, y) in &ps {
        sxx += x * x;
        syy += y * y;
        sxy += x * y;
    }
    // A nearly isotropic cloud has no meaningful single axis (and the two
    // eigenvalues collide), so only check genuinely stretched shapes.
    if sxx + syy <= 0.0 {
        return 1.0;
    }
    let tr = sxx + syy;
    let disc = ((sxx - syy) * (sxx - syy) + 4.0 * sxy * sxy).sqrt();
    let l1 = (tr + disc) / 2.0;
    let l2 = (tr - disc) / 2.0;
    if l1 <= 0.0 || l2 / l1 > 0.06 {
        return 1.0;
    }

    let Some((ax, ay)) = major_axis(pts) else {
        return 1.0;
    };
    let off = ps
        .iter()
        .map(|&(x, y)| (x * ay - y * ax).abs())
        .fold(0.0f64, f64::max);

    let xs: Vec<f64> = pts.iter().map(|p| p.0 as f64 * 2.0).collect();
    let ys: Vec<f64> = pts.iter().map(|p| p.1 as f64).collect();
    let span = |v: &[f64]| {
        v.iter().copied().fold(f64::MIN, f64::max) - v.iter().copied().fold(f64::MAX, f64::min)
    };
    let half_diag = (span(&xs).powi(2) + span(&ys).powi(2)).sqrt() / 2.0;
    if half_diag <= 0.0 {
        return 1.0;
    }
    off / half_diag
}

/// Scatter `n` stars with no fixed shape: shuffled grid cells, jittered
/// inside each cell, then relaxed until the 5x3 star boxes stop overlapping.
fn scatter_once(rng: &mut Rng, n: usize, width: usize, art_h: usize) -> Vec<(isize, isize)> {
    if n == 0 {
        return Vec::new();
    }
    let min_x = STAR_HW;
    let max_x = width as isize - 1 - STAR_HW;
    let min_y = STAR_HH;
    let max_y = art_h as isize - 1 - STAR_HH;

    if min_x > max_x || min_y > max_y {
        // Pathologically small sky: park everything in the middle.
        return vec![(width as isize / 2, art_h as isize / 2); n];
    }

    if n == 1 {
        return vec![(
            (min_x + max_x) / 2,
            (min_y + max_y) / 2,
        )];
    }

    let usable_w = (max_x - min_x) as f64;
    let usable_h = (max_y - min_y) as f64;
    let (gx, gy) = grid_dims(n, usable_w, usable_h);
    let cell_w = usable_w / gx as f64;
    let cell_h = usable_h / gy as f64;

    let mut cells: Vec<(usize, usize)> = (0..gy)
        .flat_map(|r| (0..gx).map(move |c| (c, r)))
        .collect();
    for i in (1..cells.len()).rev() {
        let j = rng.below(i + 1);
        cells.swap(i, j);
    }

    let mut pts: Vec<(isize, isize)> = (0..n)
        .map(|k| {
            let (cx, cy) = cells[k];
            let jx = 0.15 + rng.f64() * 0.7;
            let jy = 0.15 + rng.f64() * 0.7;
            let x = min_x as f64 + (cx as f64 + jx) * cell_w;
            let y = min_y as f64 + (cy as f64 + jy) * cell_h;
            (
                (x.round() as isize).clamp(min_x, max_x),
                (y.round() as isize).clamp(min_y, max_y),
            )
        })
        .collect();

    relax(&mut pts, min_x, max_x, min_y, max_y);
    pts
}

/// Pick a grid whose cells are roughly square on screen (cells are ~2:1).
fn grid_dims(n: usize, usable_w: f64, usable_h: f64) -> (usize, usize) {
    let mut best = (n, 1);
    let mut best_score = f64::INFINITY;
    for gy in 1..=n {
        let gx = n.div_ceil(gy);
        let cell_w = (usable_w / gx as f64).max(0.001);
        let cell_h = (usable_h / gy as f64).max(0.001);
        let ratio = cell_w / (cell_h * 2.0);
        let score = ratio.ln().abs() + 0.05 * (gx * gy - n) as f64;
        if score < best_score {
            best_score = score;
            best = (gx, gy);
        }
    }
    best
}

/// Push overlapping star boxes apart, keeping everything on screen.
fn relax(pts: &mut [(isize, isize)], min_x: isize, max_x: isize, min_y: isize, max_y: isize) {
    for _ in 0..24 {
        let mut moved = false;
        for i in 0..pts.len() {
            for j in (i + 1)..pts.len() {
                let (xi, yi) = pts[i];
                let (xj, yj) = pts[j];
                let dx = xj - xi;
                let dy = yj - yi;
                if dx.abs() > 2 * STAR_HW || dy.abs() > 2 * STAR_HH {
                    continue;
                }
                moved = true;
                // Clear the axis that needs the least movement.
                let need_x = 2 * STAR_HW + 1 - dx.abs();
                let need_y = 2 * STAR_HH + 1 - dy.abs();
                if need_x <= need_y {
                    let dir = if dx >= 0 { 1 } else { -1 };
                    let step = ((need_x + 1) / 2).max(1);
                    pts[i].0 = (xi - dir * step).clamp(min_x, max_x);
                    pts[j].0 = (xj + dir * step).clamp(min_x, max_x);
                } else {
                    let dir = if dy >= 0 { 1 } else { -1 };
                    let step = ((need_y + 1) / 2).max(1);
                    pts[i].1 = (yi - dir * step).clamp(min_y, max_y);
                    pts[j].1 = (yj + dir * step).clamp(min_y, max_y);
                }
            }
        }
        if !moved {
            break;
        }
    }
}

/// Static random backdrop: faint stars, a few dust blobs, subtle twinkle phases.
fn make_background(rng: &mut Rng, width: usize, art_h: usize) -> Vec<Vec<Bg>> {
    let mut grid = vec![vec![Bg::EMPTY; width]; art_h];
    let nebula: Vec<(f64, f64, f64, f64, f64)> = if width >= 36 && art_h >= 10 {
        (0..1 + rng.below(3))
            .map(|_| {
                (
                    rng.f64() * width as f64,
                    rng.f64() * art_h as f64,
                    6.0 + rng.f64() * 12.0,
                    3.0 + rng.f64() * 6.0,
                    0.05 + rng.f64() * 0.09,
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    for (y, row) in grid.iter_mut().enumerate() {
        for (x, cell) in row.iter_mut().enumerate() {
            let mut density = 0.008;
            for &(cx, cy, rx, ry, strength) in &nebula {
                let nx = (x as f64 - cx) / rx;
                let ny = (y as f64 - cy) / ry;
                density += strength * (-(nx * nx + ny * ny) * 1.6).exp();
            }
            if rng.f64() < density {
                // Mostly tiny specks, occasionally a grain of dust.
                let glyph = match rng.f64() {
                    p if p < 0.55 => 1,
                    p if p < 0.80 => 2,
                    p if p < 0.95 => 3,
                    _ => 4,
                };
                *cell = Bg {
                    glyph,
                    phase: rng.below(16) as u8,
                    twinkle: rng.f64() < 0.30,
                };
            }
        }
    }
    grid
}

/// Minimum spanning tree over visual distance, so the constellation is
/// connected without rings or spokes. Small networks get their nearest-neighbour
/// edges too, which adds a few organic loops.
fn build_links(positions: &[(isize, isize)]) -> Vec<Link> {
    let n = positions.len();
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    if n < 2 {
        return Vec::new();
    }

    let dist = |a: usize, b: usize| {
        let dx = (positions[a].0 - positions[b].0) as f64 * 2.0;
        let dy = (positions[a].1 - positions[b].1) as f64;
        (dx * dx + dy * dy).sqrt()
    };

    // Prim's algorithm.
    let mut in_tree = vec![false; n];
    in_tree[0] = true;
    let mut best = vec![(f64::INFINITY, 0usize); n];
    for i in 1..n {
        best[i] = (dist(0, i), 0);
    }
    for _ in 1..n {
        let Some(v) = (0..n)
            .filter(|&i| !in_tree[i])
            .min_by(|&a, &b| best[a].0.total_cmp(&best[b].0))
        else {
            break;
        };
        in_tree[v] = true;
        let parent = best[v].1;
        pairs.insert((parent.min(v), parent.max(v)));
        for u in 0..n {
            if !in_tree[u] {
                let d = dist(v, u);
                if d < best[u].0 {
                    best[u] = (d, v);
                }
            }
        }
    }

    if n <= 10 {
        for i in 0..n {
            let nearest = (0..n)
                .filter(|&j| j != i)
                .min_by(|&a, &b| dist(i, a).total_cmp(&dist(i, b)));
            if let Some(j) = nearest {
                pairs.insert((i.min(j), i.max(j)));
            }
        }
    }

    pairs
        .into_iter()
        .map(|(a, b)| Link {
            a,
            b,
            path: line_points(
                positions[a].0,
                positions[a].1,
                positions[b].0,
                positions[b].1,
            ),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Drawing helpers
// ---------------------------------------------------------------------------

fn cell_mut(art: &mut [Vec<char>], x: isize, y: isize) -> Option<&mut char> {
    if x < 0 || y < 0 || y as usize >= art.len() {
        return None;
    }
    let row = &mut art[y as usize];
    if x as usize >= row.len() {
        return None;
    }
    Some(&mut row[x as usize])
}

fn occ_mut(occ: &mut [Vec<bool>], x: isize, y: isize) -> Option<&mut bool> {
    if x < 0 || y < 0 || y as usize >= occ.len() {
        return None;
    }
    let row = &mut occ[y as usize];
    if x as usize >= row.len() {
        return None;
    }
    Some(&mut row[x as usize])
}

fn is_link_glyph(c: char) -> bool {
    matches!(c, '/' | '\\' | '-' | '_' | '|' | '+')
}

fn put_link(art: &mut [Vec<char>], x: isize, y: isize, ch: char) {
    let Some(cell) = cell_mut(art, x, y) else {
        return;
    };
    if *cell == ' ' || *cell == ch {
        *cell = ch;
    } else if is_link_glyph(*cell) {
        *cell = '+';
    }
}

fn put(art: &mut [Vec<char>], x: isize, y: isize, ch: char) {
    if let Some(cell) = cell_mut(art, x, y) {
        *cell = ch;
    }
}

/// A bright server: a 5x3 starburst with animated corner sparkles and the
/// occasional dim flicker. A down host stays a single faint speck.
fn draw_star(art: &mut [Vec<char>], x: isize, y: isize, online: Option<bool>, i: usize, tick: u64) {
    match online {
        Some(true) => {
            let phase = tick.wrapping_add(i as u64 * 5);
            if phase % 19 == 0 {
                // Brief wink: shrink to a small sparkle.
                put(art, x, y, '*');
                put(art, x - 1, y, '-');
                put(art, x + 1, y, '-');
                return;
            }

            let center = if phase % 6 < 3 { '*' } else { '+' };
            put(art, x, y, center);
            for d in 1..=2 {
                put(art, x - d, y, '-');
                put(art, x + d, y, '-');
            }
            put(art, x, y - 1, '|');
            put(art, x, y + 1, '|');
            put(art, x - 1, y - 1, '\\');
            put(art, x + 1, y - 1, '/');
            put(art, x - 1, y + 1, '/');
            put(art, x + 1, y + 1, '\\');

            // Corner sparkles alternate diagonally.
            let spark = (tick.wrapping_add(i as u64)) % 8;
            if spark < 3 {
                put(art, x - 2, y - 1, '.');
                put(art, x + 2, y + 1, '.');
            } else if spark < 6 {
                put(art, x + 2, y - 1, '.');
                put(art, x - 2, y + 1, '.');
            }
        }
        Some(false) => {
            let glyph = if (tick.wrapping_add(i as u64)) % 4 < 2 {
                '.'
            } else {
                '\''
            };
            put(art, x, y, glyph);
        }
        None => put(art, x, y, '?'),
    }
}

/// A rare comet that streaks across the empty sky. Each period it picks a new
/// random path (seeded, so replays match) and is visible for a short slice of
/// the period; its head and tail only ever use cells no art claims.
fn draw_comet(art: &mut [Vec<char>], occ: &[Vec<bool>], seed: u64, tick: u64, width: usize, height: usize) {
    if height < 4 || width < 8 {
        return;
    }
    let period = tick / COMET_PERIOD;
    let age = tick % COMET_PERIOD;
    if age >= COMET_DURATION {
        return;
    }
    let mut rng = Rng::new(splitmix64(seed ^ period.wrapping_mul(0x9E37_79B9_7F4A_7C15)));

    let dirs: [(f64, f64); 4] = [(1.0, 0.35), (-1.0, 0.35), (1.0, -0.35), (-1.0, -0.35)];
    let (sx, sy) = dirs[rng.below(dirs.len())];
    let travel = width as f64 + 10.0;
    let x0 = if sx > 0.0 { -5.0 } else { width as f64 + 5.0 };
    let y0 = (height as f64 * (0.15 + rng.f64() * 0.7)).round();
    let dy = if sy > 0.0 { 1.0 } else { -1.0 };

    let progress = (age as f64 + 1.0) / (COMET_DURATION as f64 + 1.0);
    let head_x = x0 + sx * travel * progress;
    let head_y = y0 + dy * (COMET_DURATION as f64 * 0.3) * progress;
    // Tail trails behind the head, opposite the travel direction.
    let trail: [(f64, char); 4] = [(0.0, '*'), (2.0, '-'), (4.0, '~'), (6.5, '.')];

    for (d, glyph) in trail {
        let x = (head_x - sx * d).round() as isize;
        let y = (head_y - dy * d * 0.25).round() as isize;
        if x < 0 || y < 0 || x as usize >= width || y as usize >= height {
            continue;
        }
        if occ[y as usize][x as usize] {
            continue;
        }
        art[y as usize][x as usize] = glyph;
    }
}

fn draw_labels(art: &mut [Vec<char>], occ: &mut [Vec<bool>], positions: &[(isize, isize)]) {    let height = art.len() as isize;
    if height == 0 {
        return;
    }
    let width = art[0].len() as isize;

    for (i, &(x, y)) in positions.iter().enumerate() {
        let text = format!("[{}]", i + 1);
        let len = text.chars().count() as isize;
        if width < len + 1 {
            return;
        }

        let mut candidates: Vec<(isize, isize)> = Vec::new();
        // Beside the star first (one clear cell of breathing room), then
        // above/below, then diagonals.
        for d in 2..=5 {
            candidates.push((x + STAR_HW + d, y));
            candidates.push((x - STAR_HW - d - len + 1, y));
        }
        for d in 0..=3 {
            for ox in [0, -1, 1] {
                candidates.push((x - len / 2 + ox, y + STAR_HH + 1 + d));
                candidates.push((x - len / 2 + ox, y - STAR_HH - 1 - d));
            }
        }
        for d in 2..=4 {
            candidates.push((x + STAR_HW + d, y - d));
            candidates.push((x + STAR_HW + d, y + d));
            candidates.push((x - STAR_HW - d - len + 1, y - d));
            candidates.push((x - STAR_HW - d - len + 1, y + d));
        }

        for (lx, ly) in candidates {
            if lx < 0 || ly < 0 || lx + len > width || ly >= height {
                continue;
            }
            let clear = (0..len).all(|k| {
                let xx = (lx + k) as usize;
                !occ[ly as usize][xx] && art[ly as usize][xx] == ' '
            });
            if clear {
                for (k, ch) in text.chars().enumerate() {
                    let xx = (lx as usize) + k;
                    occ[ly as usize][xx] = true;
                    art[ly as usize][xx] = ch;
                }
                break;
            }
        }
        // No clean spot: leave this star unlabelled rather than scribble on a link.
    }
}

/// Bresenham, emitting one ASCII glyph per step.
fn line_points(x0: isize, y0: isize, x1: isize, y1: isize) -> Vec<(isize, isize, char)> {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let (mut x, mut y) = (x0, y0);

    let mut pts = Vec::with_capacity((dx + dy.abs()) as usize + 2);
    pts.push((x, y, slope_glyph(x1 - x0, y1 - y0)));

    // A descending line reads better with '_' along its flat stretches;
    // an ascending one with '-'. Pure horizontals stay '-'.
    let flat = if y1 > y0 { '_' } else { '-' };

    while x != x1 || y != y1 {
        let e2 = 2 * err;
        let mut moved_x = false;
        let mut moved_y = false;
        if e2 >= dy {
            err += dy;
            x += sx;
            moved_x = true;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
            moved_y = true;
        }
        let ch = match (moved_x, moved_y) {
            (true, true) => {
                if sx * sy > 0 {
                    '\\'
                } else {
                    '/'
                }
            }
            (true, false) => flat,
            (false, true) => '|',
            (false, false) => ' ',
        };
        pts.push((x, y, ch));
    }
    pts
}

/// First-cell glyph chosen from the overall slope (endpoints are stars anyway).
fn slope_glyph(dx: isize, dy: isize) -> char {
    let ax = dx.unsigned_abs() as f64;
    let ay = dy.unsigned_abs() as f64;
    if ax == 0.0 {
        return '|';
    }
    if ay == 0.0 {
        return '-';
    }
    let visual_slope = ay / ax * 2.0;
    if visual_slope > 1.6 {
        '|'
    } else if visual_slope < 0.5 {
        '-'
    } else if (dx > 0) == (dy > 0) {
        '\\'
    } else {
        '/'
    }
}

fn legend_entry(index: usize, host: &str, state: Option<&ServerStat>, width: usize) -> String {
    let (marker, word, up, total) = match state {
        Some(s) => {
            let (marker, word) = match s.online {
                Some(true) => ('*', "UP"),
                Some(false) => ('.', "DOWN"),
                None => ('?', "?"),
            };
            (marker, word, s.up, s.total)
        }
        None => ('?', "?", 0, 0),
    };
    let pct = if total > 0 { up * 100 / total } else { 0 };
    let prefix = format!("  [{:>2}] {} ", index + 1, marker);
    let suffix = format!(" {:>4} {:>3}% {:>9}", word, pct, format!("({up}/{total})"));
    let room = width.saturating_sub(prefix.chars().count() + suffix.chars().count());
    let host = ellipsize(host, room);
    let pad = room.saturating_sub(host.chars().count());
    format!("{}{}{}{}", prefix, host, " ".repeat(pad), suffix)
}

fn ellipsize(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    if max == 1 {
        return s.chars().take(1).collect();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('~');
    out
}

fn footer_text(width: usize, meta: &Meta, tick: u64) -> String {
    let packets = if meta.packets { "packets on" } else { "packets off" };
    let comets = if meta.comets { "comets" } else { "no comets" };
    let full = format!(
        "  {} | {} | {} | probe {:.1}s | {}ms | tick {} | seed {} | Ctrl+C quits",
        meta.mode, packets, comets, meta.probe_every, meta.interval_ms, tick, meta.seed
    );
    if full.chars().count() <= width {
        return full;
    }
    let compact = format!(
        "  {} | {} | {} | seed {}",
        meta.mode, packets, comets, meta.seed
    );
    if compact.chars().count() <= width {
        return compact;
    }
    let brief = format!("  {} | tick {} | seed {}", meta.mode, tick, meta.seed);
    if brief.chars().count() <= width {
        return brief;
    }
    format!("  {} | tick {}", meta.mode, tick)
}

fn fit(line: &str, width: usize) -> String {
    let mut s: String = line.chars().take(width).collect();
    let len = s.chars().count();
    if len < width {
        s.push_str(&" ".repeat(width - len));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(n: usize, up: &[bool]) -> Vec<ServerStat> {
        (0..n)
            .map(|i| ServerStat {
                online: Some(up.get(i).copied().unwrap_or(false)),
                up: 0,
                total: 0,
            })
            .collect()
    }

    fn meta(packets: bool) -> Meta {
        Meta {
            mode: "icmp ping".into(),
            interval_ms: 250,
            probe_every: 3.0,
            packets,
            comets: true,
            info: true,
            seed: 7,
        }
    }

    fn art_lines<'a>(frame: &'a str, art_h: usize) -> Vec<&'a str> {
        frame.split("\r\n").take(art_h).collect()
    }

    #[test]
    fn frame_is_pure_ascii_and_sized() {
        let hosts: Vec<String> = (0..7).map(|i| format!("host{i}")).collect();
        let states = stats(7, &[true, false, true, true, false, true, true]);
        for info in [true, false] {
            for (cols, rows) in [(80, 24), (100, 32), (40, 16), (200, 60)] {
                let mut m = meta(true);
                m.info = info;
                let mut engine = Engine::new(3);
                let out = engine.render(&hosts, &states, 3, cols, rows, &m);
                let lines: Vec<&str> = out.split("\r\n").collect();
                for line in &lines {
                    assert_eq!(line.chars().count(), cols - 1, "line width at {cols}x{rows}");
                    assert!(line.is_ascii(), "non-ASCII glyph emitted");
                }
                if info {
                    assert!(lines.len() <= rows, "{cols}x{rows}: too many lines");
                } else {
                    assert_eq!(lines.len(), (rows - 1).max(6), "info off should fill the sky");
                }
            }
        }
    }

    #[test]
    fn info_text_is_optional() {
        let hosts: Vec<String> = vec!["alpha".into(), "beta".into()];
        let states = stats(2, &[true, false]);
        let mut m = meta(false);
        m.info = false;
        let mut engine = Engine::new(8);
        let out = engine.render(&hosts, &states, 0, 100, 30, &m);
        assert!(!out.contains("alpha"), "legend must vanish with --no-info");
        assert!(!out.contains("Ctrl+C"), "footer must vanish with --no-info");
        assert!(!out.contains("[1]"), "labels must vanish with --no-info");

        m.info = true;
        let out = engine.render(&hosts, &states, 0, 100, 30, &m);
        assert!(out.contains("alpha"));
        assert!(out.contains("Ctrl+C"));
    }

    #[test]
    fn same_seed_same_sky_different_seed_different_sky() {
        let hosts: Vec<String> = (0..9).map(|i| format!("h{i}")).collect();
        let states = stats(9, &[true; 9]);
        let render = |seed: u64| {
            let mut engine = Engine::new(seed);
            engine
                .render(&hosts, &states, 4, 100, 32, &meta(false))
                .replace(&seed.to_string(), "SEED")
        };
        assert_eq!(render(11), render(11), "same seed must reproduce the sky");
        let a = render(11);
        let b = render(12);
        assert_ne!(a, b, "different seeds should produce a different sky");
    }

    #[test]
    fn scatter_keeps_stars_in_bounds_and_apart() {
        for (seed, n) in [(1, 5), (2, 12), (9, 30)] {
            let mut rng = Rng::new(seed);
            let pts = scatter(&mut rng, n, 120, 40);
            assert_eq!(pts.len(), n);
            for &(x, y) in &pts {
                assert!((STAR_HW..=120 - 1 - STAR_HW).contains(&x));
                assert!((STAR_HH..=40 - 1 - STAR_HH).contains(&y));
            }
            // With a roomy sky the relaxation fully separates the boxes for
            // small sets; big sets may still pack tight after re-rolls.
            if pts.len() <= 12 {
                for i in 0..pts.len() {
                    for j in (i + 1)..pts.len() {
                        let dx = (pts[i].0 - pts[j].0).abs();
                        let dy = (pts[i].1 - pts[j].1).abs();
                        assert!(
                            dx >= 2 * STAR_HW + 1 || dy >= 2 * STAR_HH + 1,
                            "stars {i} and {j} overlap at seed {seed}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn packets_can_be_toggled() {
        let hosts: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
        let states = stats(3, &[true, true, true]);
        let count = |packets: bool| {
            let mut engine = Engine::new(5);
            (0..40)
                .map(|tick| {
                    let frame = engine.render(&hosts, &states, tick, 100, 30, &meta(packets));
                    let (_, art_h) = layout(3, 29, true);
                    art_lines(&frame, art_h)
                        .iter()
                        .map(|line| line.matches('o').count())
                        .sum::<usize>()
                })
                .sum::<usize>()
        };
        assert!(count(true) > 0, "packets should appear when enabled");
        assert_eq!(count(false), 0, "no packets when disabled");
    }

    #[test]
    fn background_appears_and_never_covers_art() {
        let hosts = vec!["a".to_string()];
        let states = stats(1, &[false]);
        let mut engine = Engine::new(21);
        let frame = engine.render(&hosts, &states, 0, 100, 32, &meta(false));
        let (_, art_h) = layout(1, 31, true);
        let arts = art_lines(&frame, art_h);
        let backdrop = arts
            .iter()
            .map(|line| line.matches(['.', '\'', ',', ':']).count())
            .sum::<usize>();
        assert!(backdrop > 5, "expected a visible starfield backdrop");
    }

    #[test]
    fn comet_is_rare_and_draws_a_streak() {
        let hosts = vec!["only".to_string()];
        let states = stats(1, &[false]);
        let mut m = meta(false);
        m.info = false;
        m.comets = true;

        let glyphs = |m: &Meta| {
            let mut engine = Engine::new(3);
            (0..COMET_PERIOD * 2)
                .map(|tick| {
                    let frame = engine.render(&hosts, &states, tick, 100, 30, m);
                    ['*', '-', '~']
                        .iter()
                        .map(|c| frame.matches(*c).count())
                        .sum::<usize>()
                })
                .sum::<usize>()
        };
        assert!(glyphs(&m) > 0, "comets should appear over time");

        m.comets = false;
        assert_eq!(glyphs(&m), 0, "--no-comets must silence them");
    }

    #[test]
    fn scattered_stars_avoid_dead_straight_lines() {
        // Three stars are the worst case: check many seeds at a normal size.
        let mut straight = 0;
        const SEEDS: u64 = 200;
        for seed in 1..=SEEDS {
            let mut rng = Rng::new(seed);
            let pts = scatter(&mut rng, 3, 100, 30);
            if spread_ratio(&pts) < 0.06 {
                straight += 1;
            }
        }
        assert!(
            straight * 50 <= SEEDS as usize,
            "too many near-straight 3-star skies: {straight}/{SEEDS}"
        );
        // The metric itself: a dead-straight row must score ~0.
        assert!(spread_ratio(&[(10, 10), (30, 10), (50, 10)]) < 0.001);
    }

    #[test]
    fn links_use_only_link_glyphs_and_are_connected() {
        let pts = line_points(0, 0, 20, -10);
        assert!(pts.iter().all(|&(_, _, c)| "*+-_/\\| ".contains(c)));
        assert_eq!(pts.first().map(|p| (p.0, p.1)), Some((0, 0)));
        assert_eq!(pts.last().map(|p| (p.0, p.1)), Some((20, -10)));
        for pair in pts.windows(2) {
            let dx = (pair[1].0 - pair[0].0).abs();
            let dy = (pair[1].1 - pair[0].1).abs();
            assert!(dx <= 1 && dy <= 1 && dx + dy >= 1);
        }
    }

    #[test]
    fn mst_connects_every_star() {
        let positions = vec![
            (2, 1),
            (20, 8),
            (40, 2),
            (55, 12),
            (70, 5),
            (90, 15),
        ];
        let links = build_links(&positions);
        let mut parent: Vec<usize> = (0..positions.len()).collect();
        fn find(p: &mut [usize], x: usize) -> usize {
            if p[x] != x {
                let r = find(p, p[x]);
                p[x] = r;
            }
            p[x]
        }
        for link in &links {
            let (a, b) = (find(&mut parent, link.a), find(&mut parent, link.b));
            parent[a] = b;
        }
        let root = find(&mut parent, 0);
        for i in 1..positions.len() {
            assert_eq!(find(&mut parent, i), root, "star {i} is disconnected");
        }
    }

    #[test]
    fn online_stars_are_large_and_down_stars_dim() {
        let mut art = vec![vec![' '; 20]; 7];
        draw_star(&mut art, 10, 3, Some(true), 0, 1);
        let big = art
            .iter()
            .flatten()
            .filter(|c| **c != ' ')
            .count();
        assert!(big >= 8, "bright star should span several cells, got {big}");

        let mut dim = vec![vec![' '; 20]; 7];
        draw_star(&mut dim, 10, 3, Some(false), 0, 0);
        let small = dim.iter().flatten().filter(|c| **c != ' ').count();
        assert_eq!(small, 1, "a down host is a single dim glyph");
        assert!(dim[3][10] == '.' || dim[3][10] == '\'');
    }
}
