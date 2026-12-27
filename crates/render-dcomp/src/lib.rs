use core_state::{NotchState, Rect};

/// Renders the current NotchState into a premultiplied-BGRA pixel buffer.
pub fn render_frame(state: &NotchState, buf: &mut [u8], width: i32, height: i32) {
    buf.fill(0);
    let r = state.island_rect();
    let radius = 16.0 + 6.0 * state.expand_t;

    // Main dark-glass pill body + subtle top border sheen
    fill_rounded_rect(buf, width, height, r, radius, [18, 20, 26, 238], true);

    // Top status row (always visible)
    let bat_color = if state.is_charging {
        [90, 230, 140, 255]
    } else if state.battery_pct <= 20 {
        [245, 95, 95, 255]
    } else {
        [225, 230, 240, 255]
    };

    // Status dot
    let dot_r = Rect::new(r.x + 14, r.y + 11, 8, 8);
    fill_rounded_rect(buf, width, height, dot_r, 4.0, bat_color, false);

    // Center text: transient notice, shelf count, or brand label
    let title = if let Some((msg, _)) = &state.notice {
        msg.as_str()
    } else if !state.shelf.is_empty() && state.expand_t < 0.5 {
        "SHELF READY"
    } else {
        "NOTCH PIXEL"
    };
    draw_text(buf, width, height, r.x + 30, r.y + 12, title, [235, 240, 250, 255]);

    // Battery readout on right edge
    let bat_text = format!("{}%", state.battery_pct.min(100));
    let bat_x = r.x + r.w - (bat_text.len() as i32 * 6) - 14;
    draw_text(buf, width, height, bat_x, r.y + 12, &bat_text, bat_color);

    // Expanded controls & file shelf
    if state.expand_t > 0.75 {
        let alpha = (((state.expand_t - 0.75) / 0.25).clamp(0.0, 1.0) * 255.0) as u8;

        // File shelf strip
        let shelf_rect = Rect::new(r.x + 18, r.y + 38, r.w - 36, 42);
        fill_rounded_rect(buf, width, height, shelf_rect, 10.0, [32, 36, 46, alpha], false);

        if state.shelf.is_empty() {
            draw_text(
                buf,
                width,
                height,
                shelf_rect.x + 12,
                shelf_rect.y + 17,
                "DROP FILES HERE  |  ALT+N TOGGLE",
                [150, 160, 180, alpha],
            );
        } else {
            let summary = state
                .shelf
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("  |  ");
            draw_text(
                buf,
                width,
                height,
                shelf_rect.x + 12,
                shelf_rect.y + 17,
                &summary[..summary.len().min(58)],
                [220, 230, 250, alpha],
            );
        }

        // Media + volume + utility buttons (shared layout with hit-test)
        for btn in state.buttons() {
            let hovered = state.hovered_action == Some(btn.action);
            let bg = if hovered {
                [68, 78, 102, alpha]
            } else {
                [40, 45, 58, alpha]
            };
            fill_rounded_rect(buf, width, height, btn.rect, 8.0, bg, false);
            let text_w = btn.label.len() as i32 * 6 - 1;
            let tx = btn.rect.x + (btn.rect.w - text_w) / 2;
            let ty = btn.rect.y + (btn.rect.h - 7) / 2;
            draw_text(buf, width, height, tx, ty, btn.label, [240, 244, 255, alpha]);
        }
    }
}

/// Reusable 256-level anti-aliased rounded-rectangle SDF drawer (premultiplied BGRA).
fn fill_rounded_rect(
    buf: &mut [u8],
    cw: i32,
    ch: i32,
    rect: Rect,
    radius: f32,
    rgba: [u8; 4],
    glass_border: bool,
) {
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.w).min(cw);
    let y1 = (rect.y + rect.h).min(ch);
    let half_w = rect.w as f32 * 0.5;
    let half_h = rect.h as f32 * 0.5;
    let cx = rect.x as f32 + half_w;
    let cy = rect.y as f32 + half_h;
    let rad = radius.min(half_w).min(half_h);

    for py in y0..y1 {
        let dy = (py as f32 + 0.5 - cy).abs() - (half_h - rad);
        for px in x0..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - (half_w - rad);
            let dist = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - rad;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let mut color = rgba;
            if glass_border && dist > -1.35 {
                color = [88, 98, 122, rgba[3]];
            }
            let a = (color[3] as f32 * cov).round() as u8;
            blend_pixel(buf, cw, px, py, [color[0], color[1], color[2], a]);
        }
    }
}

#[inline]
fn blend_pixel(buf: &mut [u8], cw: i32, x: i32, y: i32, rgba: [u8; 4]) {
    if rgba[3] == 0 {
        return;
    }
    let idx = ((y * cw + x) * 4) as usize;
    let sa = rgba[3] as u32;
    let inv_a = 255 - sa;
    let sr = (rgba[0] as u32 * sa) / 255;
    let sg = (rgba[1] as u32 * sa) / 255;
    let sb = (rgba[2] as u32 * sa) / 255;

    buf[idx] = (sb + (buf[idx] as u32 * inv_a) / 255) as u8;
    buf[idx + 1] = (sg + (buf[idx + 1] as u32 * inv_a) / 255) as u8;
    buf[idx + 2] = (sr + (buf[idx + 2] as u32 * inv_a) / 255) as u8;
    buf[idx + 3] = (sa + (buf[idx + 3] as u32 * inv_a) / 255) as u8;
}

fn draw_text(buf: &mut [u8], cw: i32, ch: i32, mut x: i32, y: i32, text: &str, rgba: [u8; 4]) {
    for ch_in in text.bytes() {
        let glyph = glyph_5x7(ch_in.to_ascii_uppercase());
        for (row, bits) in glyph.iter().enumerate() {
            let py = y + row as i32;
            if py < 0 || py >= ch {
                continue;
            }
            for col in 0..5 {
                if (bits >> (4 - col)) & 1 == 1 {
                    let px = x + col;
                    if px >= 0 && px < cw {
                        blend_pixel(buf, cw, px, py, rgba);
                    }
                }
            }
        }
        x += 6;
    }
}

fn glyph_5x7(c: u8) -> [u8; 7] {
    match c {
        b'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        b'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        b'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        b'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        b'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        b'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        b'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        b'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        b'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        b'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        b'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        b'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        b'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        b'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        b'0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        b'1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        b'3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        b'4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        b'5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        b'6' => [0x0E, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x0E],
        b'7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        b'9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        b'%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        b'+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        b'-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        b':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        b'|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        b'>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        _ => [0x00; 7],
    }
}