use crate::{format_bytes, BackendStorage, DiskUsage};
use std::f64::consts::PI;

pub const BACKEND_PALETTE: &[(&str, (f64, f64, f64))] = &[
    ("APT / Debian", (0.95, 0.34, 0.32)),      // coral red
    ("DNF / RPM", (0.24, 0.44, 0.88)),         // fedora blue
    ("Zypper / openSUSE", (0.45, 0.78, 0.25)), // opensuse green
    ("Arch", (0.18, 0.52, 0.96)),              // vivid blue
    ("AUR", (0.20, 0.78, 0.88)),               // cyan / teal
    ("Flatpak", (0.18, 0.78, 0.45)),           // emerald green
    ("Snap", (0.98, 0.62, 0.14)),              // amber orange
    ("AppImage", (0.64, 0.34, 0.95)),          // violet purple
    ("Web Apps", (0.95, 0.28, 0.72)),          // magenta pink
    ("Arch / AUR", (0.18, 0.52, 0.96)),        // vivid blue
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
pub struct DiskHitTarget {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub label: String,
    pub tooltip: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BarSegment {
    pub label: String,
    pub bytes: u64,
    pub pct_of_disk: f64,
    pub color: (f64, f64, f64),
    pub x: f64,
    pub w: f64,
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

/// Computes hit-testable regions for the Disk Overview chart:
/// - Equal-width donut gauge cards for each mounted partition (top row)
/// - Stacked horizontal storage breakdown bar for the primary partition (bottom strip)
pub fn build_disk_overview_layout(
    disks: &[DiskUsage],
    backends: &[BackendStorage],
    width: f64,
    height: f64,
) -> (Vec<DiskHitTarget>, Vec<BarSegment>, f64, f64) {
    if disks.is_empty() || width < 60.0 || height < 80.0 {
        return (Vec::new(), Vec::new(), 0.0, 0.0);
    }

    let pad = 14.0;
    let gap = 12.0;
    let bar_section_h = 64.0;
    let card_y = pad;
    let card_h = (height - pad * 2.0 - bar_section_h).max(110.0);

    let shown = disks.len().min(6);
    let total_gap = gap * (shown.saturating_sub(1) as f64);
    let card_w = ((width - pad * 2.0 - total_gap) / shown as f64).max(90.0);

    let mut targets = Vec::new();
    for (i, d) in disks.iter().take(shown).enumerate() {
        let cx = pad + i as f64 * (card_w + gap);
        let pct = if d.total_bytes > 0 {
            (d.used_bytes as f64 / d.total_bytes as f64) * 100.0
        } else {
            0.0
        };
        targets.push(DiskHitTarget {
            x: cx,
            y: card_y,
            w: card_w,
            h: card_h,
            label: d.mountpoint.clone(),
            tooltip: format!(
                "{} ({}, {}) — {} used · {} free · {} total ({:.1}%)",
                d.mountpoint,
                d.source,
                d.fstype,
                format_bytes(d.used_bytes),
                format_bytes(d.avail_bytes),
                format_bytes(d.total_bytes),
                pct
            ),
        });
    }

    // Stacked breakdown bar for primary partition (prefer "/")
    let primary = disks
        .iter()
        .find(|d| d.mountpoint == "/")
        .unwrap_or(&disks[0]);
    let bar_y = card_y + card_h + 28.0;
    let bar_h = 18.0;
    let bar_w = (width - pad * 2.0).max(20.0);
    let mut segments = Vec::new();

    if primary.total_bytes > 0 {
        let mut cursor_x = pad;
        let mut tracked_bytes: u64 = 0;

        for b in backends.iter().filter(|b| b.bytes > 0) {
            let capped = b
                .bytes
                .min(primary.used_bytes.saturating_sub(tracked_bytes));
            if capped == 0 {
                continue;
            }
            tracked_bytes = tracked_bytes.saturating_add(capped);
            let seg_w = bar_w * (capped as f64 / primary.total_bytes as f64);
            let pct_of_disk = (capped as f64 / primary.total_bytes as f64) * 100.0;
            segments.push(BarSegment {
                label: b.name.clone(),
                bytes: b.bytes,
                pct_of_disk,
                color: backend_color(&b.name),
                x: cursor_x,
                w: seg_w,
            });
            targets.push(DiskHitTarget {
                x: cursor_x,
                y: bar_y,
                w: seg_w.max(2.0),
                h: bar_h,
                label: b.name.clone(),
                tooltip: format!(
                    "{} — {} ({:.1}% of {})",
                    b.name,
                    format_bytes(b.bytes),
                    pct_of_disk,
                    primary.mountpoint
                ),
            });
            cursor_x += seg_w;
        }

        let other_bytes = primary.used_bytes.saturating_sub(tracked_bytes);
        if other_bytes > 0 {
            let seg_w = bar_w * (other_bytes as f64 / primary.total_bytes as f64);
            let pct_of_disk = (other_bytes as f64 / primary.total_bytes as f64) * 100.0;
            segments.push(BarSegment {
                label: "System / Other".to_string(),
                bytes: other_bytes,
                pct_of_disk,
                color: (0.46, 0.51, 0.59),
                x: cursor_x,
                w: seg_w,
            });
            targets.push(DiskHitTarget {
                x: cursor_x,
                y: bar_y,
                w: seg_w.max(2.0),
                h: bar_h,
                label: "System / Other".to_string(),
                tooltip: format!(
                    "System / Other — {} ({:.1}% of {})",
                    format_bytes(other_bytes),
                    pct_of_disk,
                    primary.mountpoint
                ),
            });
            cursor_x += seg_w;
        }

        if primary.avail_bytes > 0 {
            let seg_w = (pad + bar_w - cursor_x).max(0.0);
            let pct_of_disk = (primary.avail_bytes as f64 / primary.total_bytes as f64) * 100.0;
            segments.push(BarSegment {
                label: "Free".to_string(),
                bytes: primary.avail_bytes,
                pct_of_disk,
                color: (0.70, 0.74, 0.79),
                x: cursor_x,
                w: seg_w,
            });
            targets.push(DiskHitTarget {
                x: cursor_x,
                y: bar_y,
                w: seg_w.max(2.0),
                h: bar_h,
                label: "Free".to_string(),
                tooltip: format!(
                    "Free space on {} — {} ({:.1}%)",
                    primary.mountpoint,
                    format_bytes(primary.avail_bytes),
                    pct_of_disk
                ),
            });
        }
    }

    (targets, segments, bar_y, bar_h)
}

pub fn hit_test_disk_overview(
    targets: &[DiskHitTarget],
    px: f64,
    py: f64,
) -> Option<&DiskHitTarget> {
    targets
        .iter()
        .find(|t| px >= t.x && px <= t.x + t.w && py >= t.y && py <= t.y + t.h)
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

pub const TREEMAP_LEGEND_H: f64 = 34.0;

pub fn build_treemap_rects(
    backends: &[BackendStorage],
    width: f64,
    height: f64,
) -> Vec<TreemapRect> {
    let active: Vec<&BackendStorage> = backends.iter().filter(|b| b.bytes > 0).collect();
    let plot_h = (height - TREEMAP_LEGEND_H).max(10.0);
    if active.is_empty() || width < 10.0 || plot_h < 20.0 {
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
        (pad, pad, width - 2.0 * pad, plot_h - 2.0 * pad),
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
pub fn draw_disk_overview(
    cr: &gtk4::cairo::Context,
    width: f64,
    height: f64,
    dark: bool,
    disks: &[DiskUsage],
    backends: &[BackendStorage],
    hovered: Option<&DiskHitTarget>,
) -> Vec<DiskHitTarget> {
    let bg = if dark {
        (0.14, 0.14, 0.16)
    } else {
        (0.98, 0.98, 1.0)
    };
    let card_bg = if dark {
        (0.19, 0.19, 0.22)
    } else {
        (1.0, 1.0, 1.0)
    };
    let card_border = if dark {
        (1.0, 1.0, 1.0, 0.09)
    } else {
        (0.0, 0.0, 0.0, 0.08)
    };
    let track = if dark {
        (1.0, 1.0, 1.0, 0.12)
    } else {
        (0.0, 0.0, 0.0, 0.09)
    };
    let fg = if dark {
        (0.94, 0.95, 0.97)
    } else {
        (0.12, 0.13, 0.16)
    };
    let sub_fg = if dark {
        (0.68, 0.71, 0.77)
    } else {
        (0.40, 0.43, 0.49)
    };

    cr.set_source_rgb(bg.0, bg.1, bg.2);
    let _ = cr.paint();

    if disks.is_empty() {
        draw_centered_text(
            cr,
            width / 2.0,
            height / 2.0,
            "Reading disk usage…",
            13.0,
            false,
            sub_fg,
        );
        return Vec::new();
    }

    let (targets, segments, bar_y, bar_h) =
        build_disk_overview_layout(disks, backends, width, height);
    let pad = 14.0;
    let shown = disks.len().min(6);

    // 1. Drive cards with circular donut gauges
    for (i, d) in disks.iter().take(shown).enumerate() {
        let Some(t) = targets.get(i) else {
            continue;
        };
        let is_hov = hovered.map(|h| h == t).unwrap_or(false);
        let pct = if d.total_bytes > 0 {
            (d.used_bytes as f64 / d.total_bytes as f64) * 100.0
        } else {
            0.0
        };
        let frac = (pct / 100.0).clamp(0.0, 1.0);
        let ring_col = if pct >= 90.0 {
            (0.92, 0.30, 0.28)
        } else if pct >= 75.0 {
            (0.95, 0.62, 0.14)
        } else {
            (0.18, 0.76, 0.47)
        };

        draw_rounded_rect(cr, t.x, t.y, t.w, t.h, 12.0);
        cr.set_source_rgb(card_bg.0, card_bg.1, card_bg.2);
        let _ = cr.fill_preserve();
        if is_hov {
            cr.set_source_rgba(ring_col.0, ring_col.1, ring_col.2, 0.85);
            cr.set_line_width(1.8);
        } else {
            cr.set_source_rgba(card_border.0, card_border.1, card_border.2, card_border.3);
            cr.set_line_width(1.0);
        }
        let _ = cr.stroke();

        // Donut gauge
        let cx = t.x + t.w / 2.0;
        let max_r = ((t.w * 0.28).min((t.h - 68.0) * 0.48)).clamp(24.0, 44.0);
        let cy = t.y + 14.0 + max_r;
        let lw = (max_r * 0.25).clamp(6.0, 11.0);

        cr.set_line_width(lw);
        cr.set_line_cap(gtk4::cairo::LineCap::Round);
        cr.new_path();
        cr.arc(cx, cy, max_r - lw / 2.0, 0.0, 2.0 * PI);
        cr.set_source_rgba(track.0, track.1, track.2, track.3);
        let _ = cr.stroke();

        if frac > 0.002 {
            let start = -PI / 2.0;
            let end = start + frac * 2.0 * PI;
            cr.new_path();
            cr.arc(cx, cy, max_r - lw / 2.0, start, end);
            cr.set_source_rgb(ring_col.0, ring_col.1, ring_col.2);
            let _ = cr.stroke();
        }
        cr.set_line_cap(gtk4::cairo::LineCap::Butt);

        draw_centered_text(cr, cx, cy, &format!("{pct:.0}%"), 14.5, true, fg);

        // Mountpoint & sizes below donut
        let text_top = cy + max_r + 14.0;
        let max_chars = ((t.w - 16.0) / 7.2).max(8.0) as usize;
        draw_centered_text(
            cr,
            cx,
            text_top,
            &truncate_label(&d.mountpoint, max_chars),
            12.5,
            true,
            fg,
        );
        draw_centered_text(
            cr,
            cx,
            text_top + 16.0,
            &format!(
                "{} / {}",
                format_bytes(d.used_bytes),
                format_bytes(d.total_bytes)
            ),
            10.5,
            false,
            sub_fg,
        );
        draw_centered_text(
            cr,
            cx,
            text_top + 31.0,
            &format!("{} free · {}", format_bytes(d.avail_bytes), d.fstype),
            9.8,
            false,
            sub_fg,
        );
    }

    // 2. Stacked horizontal storage breakdown bar for primary partition
    let primary = disks
        .iter()
        .find(|d| d.mountpoint == "/")
        .unwrap_or(&disks[0]);
    let header_y = bar_y - 10.0;
    cr.select_font_face(
        "Sans",
        gtk4::cairo::FontSlant::Normal,
        gtk4::cairo::FontWeight::Bold,
    );
    cr.set_font_size(11.0);
    cr.set_source_rgb(fg.0, fg.1, fg.2);
    cr.move_to(pad, header_y);
    let _ = cr.show_text(&format!("Breakdown on {}", primary.mountpoint));

    let bar_w = (width - pad * 2.0).max(20.0);
    cr.save().ok();
    draw_rounded_rect(cr, pad, bar_y, bar_w, bar_h, 6.0);
    cr.clip();
    cr.set_source_rgba(track.0, track.1, track.2, track.3);
    let _ = cr.paint();

    for seg in &segments {
        if seg.w <= 0.3 {
            continue;
        }
        let is_hov = hovered
            .map(|h| h.label == seg.label && (h.y - bar_y).abs() < 1.0)
            .unwrap_or(false);
        let col = if is_hov {
            lighten(seg.color, 0.22)
        } else {
            seg.color
        };
        let alpha = if seg.label == "Free" {
            if dark {
                0.22
            } else {
                0.35
            }
        } else {
            0.96
        };
        cr.rectangle(seg.x, bar_y, seg.w, bar_h);
        cr.set_source_rgba(col.0, col.1, col.2, alpha);
        let _ = cr.fill();
    }
    cr.restore().ok();

    // Compact legend line under stacked bar
    let mut lx = pad;
    let ly = bar_y + bar_h + 15.0;
    cr.select_font_face(
        "Sans",
        gtk4::cairo::FontSlant::Normal,
        gtk4::cairo::FontWeight::Normal,
    );
    cr.set_font_size(10.0);
    for seg in &segments {
        let entry = format!("{} {}", seg.label, format_bytes(seg.bytes));
        let est_w = 14.0 + entry.len() as f64 * 5.6 + 14.0;
        if lx + est_w > width - pad {
            break;
        }
        cr.new_path();
        cr.arc(lx + 4.0, ly - 3.5, 4.0, 0.0, 2.0 * PI);
        let alpha = if seg.label == "Free" { 0.45 } else { 1.0 };
        cr.set_source_rgba(seg.color.0, seg.color.1, seg.color.2, alpha);
        let _ = cr.fill();
        cr.set_source_rgb(sub_fg.0, sub_fg.1, sub_fg.2);
        cr.move_to(lx + 12.0, ly);
        let _ = cr.show_text(&entry);
        lx += est_w;
    }

    targets
}

#[cfg(feature = "gtk")]
pub fn draw_treemap(
    cr: &gtk4::cairo::Context,
    width: f64,
    height: f64,
    dark: bool,
    backends: &[BackendStorage],
    rects: &[TreemapRect],
    hovered: Option<&TreemapRect>,
) {
    let bg = if dark {
        (0.11, 0.11, 0.13)
    } else {
        (0.95, 0.96, 0.98)
    };
    let fg = if dark {
        (0.92, 0.94, 0.97)
    } else {
        (0.14, 0.16, 0.20)
    };
    let sub_fg = if dark {
        (0.70, 0.73, 0.79)
    } else {
        (0.38, 0.41, 0.47)
    };

    cr.set_source_rgb(bg.0, bg.1, bg.2);
    let _ = cr.paint();

    if rects.is_empty() {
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

    // Pass 1: backend groups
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

    // Pass 2: individual package/file tiles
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

    // Pass 3: compact inline backend legend strip at bottom (no big ActionRow list needed)
    let plot_bottom = height - TREEMAP_LEGEND_H;
    cr.rectangle(0.0, plot_bottom, width, TREEMAP_LEGEND_H);
    if dark {
        cr.set_source_rgb(0.16, 0.16, 0.18);
    } else {
        cr.set_source_rgb(0.99, 0.99, 1.0);
    }
    let _ = cr.fill();
    cr.move_to(0.0, plot_bottom);
    cr.line_to(width, plot_bottom);
    if dark {
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
    } else {
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.08);
    }
    cr.set_line_width(1.0);
    let _ = cr.stroke();

    let mut lx = 12.0;
    let ly = plot_bottom + 21.0;
    let total_pkg: u64 = backends
        .iter()
        .fold(0u64, |acc, b| acc.saturating_add(b.bytes));
    cr.select_font_face(
        "Sans",
        gtk4::cairo::FontSlant::Normal,
        gtk4::cairo::FontWeight::Bold,
    );
    cr.set_font_size(10.5);
    for b in backends.iter().filter(|b| b.available || b.bytes > 0) {
        let pct = if total_pkg > 0 && b.bytes > 0 {
            format!(" ({:.0}%)", (b.bytes as f64 / total_pkg as f64) * 100.0)
        } else {
            String::new()
        };
        let label = format!("{} {}{pct}", b.name, format_bytes(b.bytes));
        let est_w = 14.0 + label.len() as f64 * 6.0 + 16.0;
        if lx + est_w > width - 10.0 {
            break;
        }
        let col = backend_color(&b.name);
        cr.new_path();
        cr.arc(lx + 4.5, ly - 3.5, 4.5, 0.0, 2.0 * PI);
        cr.set_source_rgba(col.0, col.1, col.2, if b.bytes > 0 { 1.0 } else { 0.35 });
        let _ = cr.fill();
        cr.set_source_rgb(
            if b.bytes > 0 { fg.0 } else { sub_fg.0 },
            if b.bytes > 0 { fg.1 } else { sub_fg.1 },
            if b.bytes > 0 { fg.2 } else { sub_fg.2 },
        );
        cr.move_to(lx + 13.0, ly);
        let _ = cr.show_text(&label);
        lx += est_w;
    }

    // Pass 4: centered floating label badge for hovered tile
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
            let by = (plot_bottom - bh) / 2.0;
            draw_rounded_rect(cr, bx, by, bw, bh, 7.0);
            cr.set_source_rgba(0.08, 0.09, 0.12, 0.86);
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
    fn disk_overview_gives_every_disk_equal_card() {
        let disks = vec![
            DiskUsage {
                source: "/dev/sda2".to_string(),
                fstype: "ext4".to_string(),
                mountpoint: "/".to_string(),
                total_bytes: 100_000,
                used_bytes: 86_000,
                avail_bytes: 14_000,
            },
            DiskUsage {
                source: "/dev/sda1".to_string(),
                fstype: "vfat".to_string(),
                mountpoint: "/boot/efi".to_string(),
                total_bytes: 500,
                used_bytes: 5,
                avail_bytes: 495,
            },
        ];
        let backends = vec![BackendStorage {
            name: "Flatpak".to_string(),
            bytes: 15_000,
            detail: "apps".to_string(),
            available: true,
            children: vec![],
        }];
        let (targets, segments, _, _) = build_disk_overview_layout(&disks, &backends, 800.0, 260.0);
        // First two targets are equal-width drive cards
        assert!((targets[0].w - targets[1].w).abs() < 0.01);
        assert!(segments.iter().any(|s| s.label == "Flatpak"));
        assert!(segments.iter().any(|s| s.label == "Free"));
        let hit = hit_test_disk_overview(&targets, targets[1].x + 10.0, targets[1].y + 10.0);
        assert_eq!(hit.unwrap().label, "/boot/efi");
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
        let hit = hit_test_treemap(&rects, 100.0, 50.0).unwrap();
        assert!(!hit.is_group);
        assert_eq!(hit.label, "Obsidian.AppImage");
    }
}
