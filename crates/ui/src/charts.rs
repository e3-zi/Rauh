use crate::{format_bytes, BackendStorage, DiskUsage};
use std::f64::consts::PI;

pub const BACKEND_PALETTE: &[(&str, (f64, f64, f64))] = &[
    ("APT / Debian", (0.95, 0.34, 0.32)), // coral red
    ("Arch", (0.18, 0.52, 0.96)),         // vivid blue
    ("AUR", (0.20, 0.78, 0.88)),          // cyan / teal
    ("Flatpak", (0.18, 0.78, 0.45)),      // emerald green
    ("Snap", (0.98, 0.62, 0.14)),         // amber orange
    ("AppImage", (0.64, 0.34, 0.95)),     // violet purple
    ("Web Apps", (0.95, 0.28, 0.72)),     // magenta pink
    ("Arch / AUR", (0.18, 0.52, 0.96)),   // vivid blue
];

const DISK_PALETTE: &[(f64, f64, f64)] = &[
    (0.22, 0.52, 0.86), // steel blue
    (0.92, 0.50, 0.18), // warm orange
    (0.18, 0.72, 0.50), // sea green
    (0.60, 0.36, 0.88), // amethyst
    (0.90, 0.72, 0.14), // gold
    (0.86, 0.30, 0.48), // rose
];

pub fn backend_color(name: &str) -> (f64, f64, f64) {
    for (n, col) in BACKEND_PALETTE {
        if *n == name {
            return *col;
        }
    }
    (0.50, 0.56, 0.66)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SunburstSlice {
    pub label: String,
    pub detail: String,
    pub bytes: u64,
    pub share_pct: f64,
    pub ring: usize,
    pub start_angle: f64,
    pub end_angle: f64,
    pub color: (f64, f64, f64),
    pub alpha: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreemapRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub label: String,
    pub backend: String,
    pub bytes: u64,
    pub color: (f64, f64, f64),
    pub is_group: bool,
}

/// Builds concentric sunburst arcs:
/// - Ring 0: mounted disk partitions
/// - Ring 1: used vs free within each partition
/// - Ring 2: package manager backends inside the root (or largest) partition's used space
/// - Ring 3: top individual packages/files inside wide backend arcs
pub fn build_sunburst_slices(
    disks: &[DiskUsage],
    backends: &[BackendStorage],
) -> Vec<SunburstSlice> {
    let total_all: u64 = disks
        .iter()
        .fold(0u64, |acc, d| acc.saturating_add(d.total_bytes));
    if total_all == 0 {
        return Vec::new();
    }

    let primary_idx = disks
        .iter()
        .position(|d| d.mountpoint == "/")
        .unwrap_or_else(|| {
            disks
                .iter()
                .enumerate()
                .max_by_key(|(_, d)| d.total_bytes)
                .map(|(i, _)| i)
                .unwrap_or(0)
        });

    let mut slices = Vec::new();
    let full = 2.0 * PI;
    let mut cursor = -PI / 2.0;

    for (idx, disk) in disks.iter().enumerate() {
        let span = full * (disk.total_bytes as f64 / total_all as f64);
        if span < 0.002 {
            cursor += span;
            continue;
        }
        let d_start = cursor;
        let d_end = cursor + span;
        let col = DISK_PALETTE[idx % DISK_PALETTE.len()];
        let disk_pct = (disk.used_bytes as f64 / disk.total_bytes as f64) * 100.0;

        // Ring 0: partition arc
        slices.push(SunburstSlice {
            label: disk.mountpoint.clone(),
            detail: format!("{} ({}) · {:.1}% used", disk.source, disk.fstype, disk_pct),
            bytes: disk.total_bytes,
            share_pct: (disk.total_bytes as f64 / total_all as f64) * 100.0,
            ring: 0,
            start_angle: d_start,
            end_angle: d_end,
            color: col,
            alpha: 0.92,
        });

        // Ring 1: used vs free
        let used_ratio = (disk.used_bytes as f64 / disk.total_bytes as f64).clamp(0.0, 1.0);
        let used_span = span * used_ratio;
        let used_end = d_start + used_span;

        if used_span >= 0.002 {
            slices.push(SunburstSlice {
                label: format!("Used ({})", disk.mountpoint),
                detail: format!("{:.1}% of {}", disk_pct, format_bytes(disk.total_bytes)),
                bytes: disk.used_bytes,
                share_pct: disk_pct,
                ring: 1,
                start_angle: d_start,
                end_angle: used_end,
                color: lighten(col, 0.14),
                alpha: 0.95,
            });
        }
        if d_end - used_end >= 0.002 {
            let free_pct = 100.0 - disk_pct;
            slices.push(SunburstSlice {
                label: format!("Free ({})", disk.mountpoint),
                detail: format!("{:.1}% of {}", free_pct, format_bytes(disk.total_bytes)),
                bytes: disk.avail_bytes,
                share_pct: free_pct,
                ring: 1,
                start_angle: used_end,
                end_angle: d_end,
                color: (0.60, 0.64, 0.70),
                alpha: 0.45,
            });
        }

        // Ring 2 & 3: package manager breakdown on primary partition's used space
        if idx == primary_idx && used_span >= 0.02 && disk.used_bytes > 0 {
            let mut b_cursor = d_start;
            let mut tracked_sum: u64 = 0;

            for b in backends.iter().filter(|b| b.bytes > 0) {
                let capped = b.bytes.min(disk.used_bytes.saturating_sub(tracked_sum));
                if capped == 0 {
                    continue;
                }
                tracked_sum = tracked_sum.saturating_add(capped);
                let b_span = used_span * (capped as f64 / disk.used_bytes as f64);
                if b_span < 0.004 {
                    b_cursor += b_span;
                    continue;
                }
                let b_start = b_cursor;
                let b_end = b_cursor + b_span;
                let b_col = backend_color(&b.name);
                let b_pct = (b.bytes as f64 / disk.used_bytes as f64) * 100.0;

                slices.push(SunburstSlice {
                    label: b.name.clone(),
                    detail: format!("{} · {:.1}% of used", b.detail, b_pct),
                    bytes: b.bytes,
                    share_pct: b_pct,
                    ring: 2,
                    start_angle: b_start,
                    end_angle: b_end,
                    color: b_col,
                    alpha: 0.94,
                });

                // Ring 3: top individual items inside wide backend arcs
                if b_span >= 0.08 && !b.children.is_empty() && b.bytes > 0 {
                    let mut c_cursor = b_start;
                    for (ci, child) in b.children.iter().take(18).enumerate() {
                        if child.bytes == 0 {
                            continue;
                        }
                        let c_span = b_span * (child.bytes as f64 / b.bytes as f64);
                        if c_span < 0.012 {
                            c_cursor += c_span;
                            continue;
                        }
                        let c_end = (c_cursor + c_span).min(b_end);
                        let shade = if ci % 2 == 0 { 0.22 } else { -0.06 };
                        slices.push(SunburstSlice {
                            label: child.name.clone(),
                            detail: format!("{} · {}", b.name, format_bytes(child.bytes)),
                            bytes: child.bytes,
                            share_pct: (child.bytes as f64 / b.bytes as f64) * 100.0,
                            ring: 3,
                            start_angle: c_cursor,
                            end_angle: c_end,
                            color: lighten(b_col, shade),
                            alpha: 0.90,
                        });
                        c_cursor = c_end;
                    }
                }
                b_cursor = b_end;
            }

            // Remaining system / user data
            let other_bytes = disk.used_bytes.saturating_sub(tracked_sum);
            if used_end - b_cursor >= 0.005 && other_bytes > 0 {
                let other_pct = (other_bytes as f64 / disk.used_bytes as f64) * 100.0;
                slices.push(SunburstSlice {
                    label: "System / Other".to_string(),
                    detail: format!("{:.1}% of used disk", other_pct),
                    bytes: other_bytes,
                    share_pct: other_pct,
                    ring: 2,
                    start_angle: b_cursor,
                    end_angle: used_end,
                    color: (0.48, 0.52, 0.58),
                    alpha: 0.72,
                });
            }
        }

        cursor = d_end;
    }

    slices
}

/// Geometry helper shared between sunburst drawing and hit-testing.
pub fn sunburst_radii(width: f64, height: f64) -> (f64, f64, f64) {
    let cx = width / 2.0;
    let cy = height / 2.0;
    let max_r = (width.min(height) / 2.0 - 12.0).max(40.0);
    (cx, cy, max_r)
}

fn ring_bounds(max_r: f64, ring: usize) -> (f64, f64) {
    match ring {
        0 => (max_r * 0.34, max_r * 0.54),
        1 => (max_r * 0.56, max_r * 0.71),
        2 => (max_r * 0.73, max_r * 0.88),
        _ => (max_r * 0.90, max_r * 1.00),
    }
}

pub fn hit_test_sunburst(
    slices: &[SunburstSlice],
    width: f64,
    height: f64,
    px: f64,
    py: f64,
) -> Option<&SunburstSlice> {
    let (cx, cy, max_r) = sunburst_radii(width, height);
    let dx = px - cx;
    let dy = py - cy;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist < max_r * 0.34 || dist > max_r {
        return None;
    }
    let mut angle = dy.atan2(dx);
    if angle < -PI / 2.0 {
        angle += 2.0 * PI;
    }
    slices.iter().find(|s| {
        let (r_in, r_out) = ring_bounds(max_r, s.ring);
        dist >= r_in && dist <= r_out && angle >= s.start_angle && angle <= s.end_angle
    })
}

/// Squarified treemap layout (Bruls, Huizinga, van Wijk).
/// Returns `(original_index, x, y, w, h)` for every positive-value item.
pub fn squarify_treemap(
    items: &[(usize, u64)],
    rect: (f64, f64, f64, f64),
) -> Vec<(usize, f64, f64, f64, f64)> {
    let (mut x, mut y, mut w, mut h) = rect;
    if w <= 0.5 || h <= 0.5 {
        return Vec::new();
    }
    let mut filtered: Vec<(usize, f64)> = items
        .iter()
        .filter(|(_, v)| *v > 0)
        .map(|(i, v)| (*i, *v as f64))
        .collect();
    if filtered.is_empty() {
        return Vec::new();
    }
    filtered.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let total_val: f64 = filtered.iter().map(|(_, v)| *v).sum();
    if total_val <= 0.0 {
        return Vec::new();
    }
    let total_area = w * h;
    let areas: Vec<(usize, f64)> = filtered
        .into_iter()
        .map(|(i, v)| (i, v * total_area / total_val))
        .collect();

    let mut out = Vec::with_capacity(areas.len());
    let mut row: Vec<(usize, f64)> = Vec::new();
    let mut idx = 0;

    while idx < areas.len() {
        let short_side = w.min(h).max(1.0);
        let next = areas[idx];
        if row.is_empty() {
            row.push(next);
            idx += 1;
            continue;
        }
        let cur_worst = worst_ratio(&row, short_side);
        row.push(next);
        let new_worst = worst_ratio(&row, short_side);
        if new_worst <= cur_worst {
            idx += 1;
        } else {
            row.pop();
            layout_row(&row, &mut x, &mut y, &mut w, &mut h, &mut out);
            row.clear();
        }
    }
    if !row.is_empty() {
        layout_row(&row, &mut x, &mut y, &mut w, &mut h, &mut out);
    }
    out
}

fn worst_ratio(row: &[(usize, f64)], side: f64) -> f64 {
    let sum: f64 = row.iter().map(|(_, a)| *a).sum();
    let mut min_a = f64::MAX;
    let mut max_a = 0.0_f64;
    for (_, a) in row {
        if *a < min_a {
            min_a = *a;
        }
        if *a > max_a {
            max_a = *a;
        }
    }
    if min_a <= 0.0 || sum <= 0.0 {
        return f64::MAX;
    }
    let s2 = side * side;
    let sum2 = sum * sum;
    ((s2 * max_a) / sum2).max(sum2 / (s2 * min_a))
}

fn layout_row(
    row: &[(usize, f64)],
    x: &mut f64,
    y: &mut f64,
    w: &mut f64,
    h: &mut f64,
    out: &mut Vec<(usize, f64, f64, f64, f64)>,
) {
    let sum: f64 = row.iter().map(|(_, a)| *a).sum();
    if sum <= 0.0 {
        return;
    }
    if *w >= *h {
        let strip_w = (sum / (*h).max(1.0)).min(*w);
        let mut cy = *y;
        for (i, a) in row {
            let rh = a / strip_w.max(1e-6);
            out.push((*i, *x, cy, strip_w, rh));
            cy += rh;
        }
        *x += strip_w;
        *w = (*w - strip_w).max(0.0);
    } else {
        let strip_h = (sum / (*w).max(1.0)).min(*h);
        let mut cx = *x;
        for (i, a) in row {
            let rw = a / strip_h.max(1e-6);
            out.push((*i, cx, *y, rw, strip_h));
            cx += rw;
        }
        *y += strip_h;
        *h = (*h - strip_h).max(0.0);
    }
}

pub fn build_treemap_rects(
    backends: &[BackendStorage],
    width: f64,
    height: f64,
) -> Vec<TreemapRect> {
    let active: Vec<&BackendStorage> = backends.iter().filter(|b| b.bytes > 0).collect();
    if active.is_empty() || width < 10.0 || height < 10.0 {
        return Vec::new();
    }
    let top_items: Vec<(usize, u64)> = active
        .iter()
        .enumerate()
        .map(|(i, b)| (i, b.bytes))
        .collect();
    let pad = 2.0;
    let group_layout = squarify_treemap(
        &top_items,
        (pad, pad, width - 2.0 * pad, height - 2.0 * pad),
    );

    let mut rects = Vec::new();
    for (gi, gx, gy, gw, gh) in group_layout {
        let b = active[gi];
        let base_col = backend_color(&b.name);
        rects.push(TreemapRect {
            x: gx,
            y: gy,
            w: gw,
            h: gh,
            label: b.name.clone(),
            backend: b.name.clone(),
            bytes: b.bytes,
            color: base_col,
            is_group: true,
        });

        if !b.children.is_empty() && gw > 6.0 && gh > 6.0 {
            let inner_pad = 1.5;
            let child_items: Vec<(usize, u64)> = b
                .children
                .iter()
                .enumerate()
                .map(|(i, c)| (i, c.bytes))
                .collect();
            let child_layout = squarify_treemap(
                &child_items,
                (
                    gx + inner_pad,
                    gy + inner_pad,
                    (gw - 2.0 * inner_pad).max(0.0),
                    (gh - 2.0 * inner_pad).max(0.0),
                ),
            );
            for (ci, cx, cy, cw, ch) in child_layout {
                if cw < 1.5 || ch < 1.5 {
                    continue;
                }
                let child = &b.children[ci];
                let jitter = ((ci % 7) as f64 - 3.0) * 0.045;
                rects.push(TreemapRect {
                    x: cx,
                    y: cy,
                    w: cw,
                    h: ch,
                    label: child.name.clone(),
                    backend: b.name.clone(),
                    bytes: child.bytes,
                    color: lighten(base_col, jitter),
                    is_group: false,
                });
            }
        }
    }
    rects
}

pub fn hit_test_treemap(rects: &[TreemapRect], px: f64, py: f64) -> Option<&TreemapRect> {
    // Prefer leaf tiles over outer group boxes
    rects
        .iter()
        .filter(|r| !r.is_group)
        .find(|r| px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h)
        .or_else(|| {
            rects
                .iter()
                .find(|r| px >= r.x && px <= r.x + r.w && py >= r.y && py <= r.y + r.h)
        })
}

fn lighten(color: (f64, f64, f64), amount: f64) -> (f64, f64, f64) {
    if amount >= 0.0 {
        (
            (color.0 + (1.0 - color.0) * amount).clamp(0.0, 1.0),
            (color.1 + (1.0 - color.1) * amount).clamp(0.0, 1.0),
            (color.2 + (1.0 - color.2) * amount).clamp(0.0, 1.0),
        )
    } else {
        let f = (1.0 + amount).clamp(0.0, 1.0);
        (color.0 * f, color.1 * f, color.2 * f)
    }
}

#[cfg(feature = "gtk")]
pub fn draw_sunburst(
    cr: &gtk4::cairo::Context,
    width: f64,
    height: f64,
    dark: bool,
    disks: &[DiskUsage],
    backends: &[BackendStorage],
    hovered: Option<&SunburstSlice>,
) {
    let (cx, cy, max_r) = sunburst_radii(width, height);
    let bg = if dark {
        (0.14, 0.14, 0.16)
    } else {
        (0.98, 0.98, 0.99)
    };
    let sep = if dark {
        (0.11, 0.11, 0.13)
    } else {
        (1.0, 1.0, 1.0)
    };
    let fg = if dark {
        (0.94, 0.95, 0.97)
    } else {
        (0.12, 0.13, 0.16)
    };
    let sub_fg = if dark {
        (0.72, 0.75, 0.80)
    } else {
        (0.38, 0.41, 0.47)
    };

    // Soft card fill
    cr.set_source_rgb(bg.0, bg.1, bg.2);
    let _ = cr.paint();

    let slices = build_sunburst_slices(disks, backends);
    if slices.is_empty() {
        draw_centered_text(cr, cx, cy, "Reading disk usage…", 13.0, false, sub_fg);
        return;
    }

    for s in &slices {
        let (r_in, r_out) = ring_bounds(max_r, s.ring);
        let is_hov = hovered.map(|h| h == s).unwrap_or(false);
        let col = if is_hov {
            lighten(s.color, 0.24)
        } else {
            s.color
        };

        cr.new_path();
        cr.arc(cx, cy, r_out, s.start_angle, s.end_angle);
        cr.arc_negative(cx, cy, r_in, s.end_angle, s.start_angle);
        cr.close_path();

        cr.set_source_rgba(col.0, col.1, col.2, if is_hov { 1.0 } else { s.alpha });
        let _ = cr.fill_preserve();
        cr.set_source_rgba(sep.0, sep.1, sep.2, if is_hov { 0.95 } else { 0.85 });
        cr.set_line_width(if is_hov { 2.0 } else { 1.1 });
        let _ = cr.stroke();

        // Draw short label inside sufficiently wide arcs (rings 0 and 2)
        let span = s.end_angle - s.start_angle;
        if (s.ring == 0 || s.ring == 2) && span >= 0.42 && (r_out - r_in) >= 18.0 {
            let mid_a = (s.start_angle + s.end_angle) / 2.0;
            let mid_r = (r_in + r_out) / 2.0;
            let lx = cx + mid_r * mid_a.cos();
            let ly = cy + mid_r * mid_a.sin();
            let text = truncate_label(&s.label, 12);
            let lum = 0.299 * col.0 + 0.587 * col.1 + 0.114 * col.2;
            let txt_col = if lum > 0.62 {
                (0.08, 0.09, 0.11)
            } else {
                (1.0, 1.0, 1.0)
            };
            draw_centered_text(cr, lx, ly, &text, 10.5, true, txt_col);
        }
    }

    // Center summary circle
    let center_r = max_r * 0.315;
    cr.new_path();
    cr.arc(cx, cy, center_r, 0.0, 2.0 * PI);
    if let Some(h) = hovered {
        cr.set_source_rgba(
            h.color.0 * 0.35 + bg.0 * 0.65,
            h.color.1 * 0.35 + bg.1 * 0.65,
            h.color.2 * 0.35 + bg.2 * 0.65,
            1.0,
        );
        let _ = cr.fill_preserve();
        cr.set_source_rgba(h.color.0, h.color.1, h.color.2, 0.9);
        cr.set_line_width(2.0);
        let _ = cr.stroke();

        draw_centered_text(
            cr,
            cx,
            cy - 15.0,
            &truncate_label(&h.label, 14),
            11.5,
            true,
            fg,
        );
        draw_centered_text(cr, cx, cy + 3.0, &format_bytes(h.bytes), 13.0, true, fg);
        draw_centered_text(
            cr,
            cx,
            cy + 20.0,
            &format!("{:.1}%", h.share_pct),
            10.5,
            false,
            sub_fg,
        );
    } else {
        let total: u64 = disks
            .iter()
            .fold(0u64, |acc, d| acc.saturating_add(d.total_bytes));
        let used: u64 = disks
            .iter()
            .fold(0u64, |acc, d| acc.saturating_add(d.used_bytes));
        let pct = if total > 0 {
            (used as f64 / total as f64) * 100.0
        } else {
            0.0
        };
        let accent = if pct >= 90.0 {
            (0.92, 0.30, 0.28)
        } else if pct >= 75.0 {
            (0.95, 0.60, 0.14)
        } else {
            (0.22, 0.54, 0.90)
        };
        cr.set_source_rgba(accent.0, accent.1, accent.2, if dark { 0.26 } else { 0.12 });
        let _ = cr.fill_preserve();
        cr.set_source_rgba(accent.0, accent.1, accent.2, 0.85);
        cr.set_line_width(2.2);
        let _ = cr.stroke();

        draw_centered_text(cr, cx, cy - 16.0, "Total Used", 10.5, false, sub_fg);
        draw_centered_text(cr, cx, cy + 2.0, &format_bytes(used), 14.0, true, fg);
        draw_centered_text(
            cr,
            cx,
            cy + 19.0,
            &format!("{pct:.0}% of {}", format_bytes(total)),
            9.8,
            false,
            sub_fg,
        );
    }
}

#[cfg(feature = "gtk")]
pub fn draw_treemap(
    cr: &gtk4::cairo::Context,
    width: f64,
    height: f64,
    dark: bool,
    rects: &[TreemapRect],
    hovered: Option<&TreemapRect>,
) {
    let bg = if dark {
        (0.11, 0.11, 0.13)
    } else {
        (0.94, 0.95, 0.97)
    };
    cr.set_source_rgb(bg.0, bg.1, bg.2);
    let _ = cr.paint();

    if rects.is_empty() {
        let sub_fg = if dark {
            (0.72, 0.75, 0.80)
        } else {
            (0.38, 0.41, 0.47)
        };
        draw_centered_text(
            cr,
            width / 2.0,
            height / 2.0,
            "Calculating package storage…",
            13.0,
            false,
            sub_fg,
        );
        return;
    }

    let group_border = if dark {
        (0.08, 0.08, 0.10, 0.95)
    } else {
        (1.0, 1.0, 1.0, 0.95)
    };
    let leaf_border = if dark {
        (0.08, 0.08, 0.10, 0.55)
    } else {
        (0.10, 0.10, 0.12, 0.25)
    };

    // Pass 1: groups
    for r in rects.iter().filter(|r| r.is_group) {
        cr.rectangle(r.x, r.y, r.w, r.h);
        cr.set_source_rgb(r.color.0, r.color.1, r.color.2);
        let _ = cr.fill_preserve();
        cr.set_source_rgba(
            group_border.0,
            group_border.1,
            group_border.2,
            group_border.3,
        );
        cr.set_line_width(2.0);
        let _ = cr.stroke();
    }

    // Pass 2: leaf tiles
    for r in rects.iter().filter(|r| !r.is_group) {
        let is_hov = hovered.map(|h| h == r).unwrap_or(false);
        let col = if is_hov {
            lighten(r.color, 0.28)
        } else {
            r.color
        };
        cr.rectangle(r.x, r.y, r.w, r.h);
        cr.set_source_rgb(col.0, col.1, col.2);
        let _ = cr.fill_preserve();
        if is_hov {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.95);
            cr.set_line_width(2.0);
        } else {
            cr.set_source_rgba(leaf_border.0, leaf_border.1, leaf_border.2, leaf_border.3);
            cr.set_line_width(0.8);
        }
        let _ = cr.stroke();

        // Inline label for big tiles
        if r.w >= 78.0 && r.h >= 34.0 && !is_hov {
            let lum = 0.299 * col.0 + 0.587 * col.1 + 0.114 * col.2;
            let txt_col = if lum > 0.62 {
                (0.08, 0.09, 0.11)
            } else {
                (1.0, 1.0, 1.0)
            };
            let max_chars = ((r.w - 10.0) / 6.5).max(4.0) as usize;
            let lbl = truncate_label(&r.label, max_chars);
            draw_centered_text(
                cr,
                r.x + r.w / 2.0,
                r.y + r.h / 2.0 - 5.0,
                &lbl,
                10.0,
                true,
                txt_col,
            );
            draw_centered_text(
                cr,
                r.x + r.w / 2.0,
                r.y + r.h / 2.0 + 9.0,
                &format_bytes(r.bytes),
                9.2,
                false,
                txt_col,
            );
        }
    }

    // Pass 3: centered floating label badge for hovered tile (like "2.42 GB on disk")
    if let Some(h) = hovered {
        let title = if h.is_group {
            format!("{} · {} on disk", h.backend, format_bytes(h.bytes))
        } else {
            format!(
                "{} › {} · {} on disk",
                h.backend,
                truncate_label(&h.label, 28),
                format_bytes(h.bytes)
            )
        };
        cr.select_font_face(
            "Sans",
            gtk4::cairo::FontSlant::Normal,
            gtk4::cairo::FontWeight::Bold,
        );
        cr.set_font_size(12.5);
        if let Ok(ext) = cr.text_extents(&title) {
            let bw = ext.width() + 22.0;
            let bh = 28.0;
            let bx = (width - bw) / 2.0;
            let by = (height - bh) / 2.0;
            draw_rounded_rect(cr, bx, by, bw, bh, 7.0);
            cr.set_source_rgba(0.08, 0.09, 0.12, 0.84);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.25);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.move_to(
                bx + 11.0 - ext.x_bearing(),
                by + (bh + ext.height()) / 2.0 - 1.0,
            );
            let _ = cr.show_text(&title);
        }
    }
}

#[cfg(feature = "gtk")]
fn draw_rounded_rect(cr: &gtk4::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let rad = r.min(w / 2.0).min(h / 2.0);
    cr.new_path();
    cr.arc(x + w - rad, y + rad, rad, -PI / 2.0, 0.0);
    cr.arc(x + w - rad, y + h - rad, rad, 0.0, PI / 2.0);
    cr.arc(x + rad, y + h - rad, rad, PI / 2.0, PI);
    cr.arc(x + rad, y + rad, rad, PI, 1.5 * PI);
    cr.close_path();
}

#[cfg(feature = "gtk")]
fn draw_centered_text(
    cr: &gtk4::cairo::Context,
    cx: f64,
    cy: f64,
    text: &str,
    size: f64,
    bold: bool,
    color: (f64, f64, f64),
) {
    let weight = if bold {
        gtk4::cairo::FontWeight::Bold
    } else {
        gtk4::cairo::FontWeight::Normal
    };
    cr.select_font_face("Sans", gtk4::cairo::FontSlant::Normal, weight);
    cr.set_font_size(size);
    if let Ok(ext) = cr.text_extents(text) {
        cr.set_source_rgb(color.0, color.1, color.2);
        let x = cx - (ext.width() / 2.0 + ext.x_bearing());
        let y = cy - (ext.height() / 2.0 + ext.y_bearing());
        cr.move_to(x, y);
        let _ = cr.show_text(text);
    }
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!(
            "{}…",
            taken
                .chars()
                .take(max_chars.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StorageChild;

    #[test]
    fn squarify_treemap_conserves_area_and_bounds() {
        let items = vec![(0, 600), (1, 300), (2, 100)];
        let rects = squarify_treemap(&items, (0.0, 0.0, 200.0, 100.0));
        assert_eq!(rects.len(), 3);
        let total_area: f64 = rects.iter().map(|(_, _, _, w, h)| w * h).sum();
        assert!((total_area - 20_000.0).abs() < 1.0);
        for (_, x, y, w, h) in rects {
            assert!(x >= -0.01 && y >= -0.01);
            assert!(x + w <= 200.01 && y + h <= 100.01);
        }
    }

    #[test]
    fn sunburst_and_hit_test_work() {
        let disks = vec![DiskUsage {
            source: "/dev/sda2".to_string(),
            fstype: "ext4".to_string(),
            mountpoint: "/".to_string(),
            total_bytes: 1000,
            used_bytes: 600,
            avail_bytes: 400,
        }];
        let backends = vec![BackendStorage {
            name: "Flatpak".to_string(),
            bytes: 300,
            detail: "2 apps".to_string(),
            available: true,
            children: vec![
                StorageChild {
                    name: "AppA".to_string(),
                    bytes: 200,
                },
                StorageChild {
                    name: "AppB".to_string(),
                    bytes: 100,
                },
            ],
        }];
        let slices = build_sunburst_slices(&disks, &backends);
        assert!(slices.iter().any(|s| s.ring == 0 && s.label == "/"));
        assert!(slices.iter().any(|s| s.ring == 2 && s.label == "Flatpak"));
        assert!(slices.iter().any(|s| s.ring == 3 && s.label == "AppA"));
        // Center point should miss slices
        assert!(hit_test_sunburst(&slices, 300.0, 300.0, 150.0, 150.0).is_none());
    }

    #[test]
    fn treemap_hit_test_prefers_leaf_tile() {
        let backends = vec![BackendStorage {
            name: "AppImage".to_string(),
            bytes: 100,
            detail: "1 file(s)".to_string(),
            available: true,
            children: vec![StorageChild {
                name: "Obsidian.AppImage".to_string(),
                bytes: 100,
            }],
        }];
        let rects = build_treemap_rects(&backends, 200.0, 150.0);
        let hit = hit_test_treemap(&rects, 100.0, 75.0).unwrap();
        assert!(!hit.is_group);
        assert_eq!(hit.label, "Obsidian.AppImage");
    }
}
