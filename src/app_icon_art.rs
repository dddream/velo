// Shared pure-Rust procedural artwork & Win32 DIB encoder for the Velo app icon.
// Included by both `build.rs` (for embedding the multi-resolution PE `.rsrc` icon into `velo.exe`)
// and `src/ui/icons.rs` (for the runtime window icon and DPI-aware system tray HICON).

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - r
}

#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 1e-8 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
fn over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-6 {
        return [0.0; 4];
    }
    let inv = 1.0 / out_a;
    [
        (src[0] * sa + dst[0] * da * (1.0 - sa)) * inv,
        (src[1] * sa + dst[1] * da * (1.0 - sa)) * inv,
        (src[2] * sa + dst[2] * da * (1.0 - sa)) * inv,
        out_a,
    ]
}

/// Evaluates the new Velo icon ("Velocity Folder-Wing") at normalized coordinates `(u, v)` in `[0, 1]`.
fn sample_velo_icon(u: f32, v: f32, aa: f32) -> [f32; 4] {
    let cx = u - 0.5;
    let cy = v - 0.5;

    // 1. Outer modern Windows 11 squircle badge
    let badge_d = sd_rounded_box(cx, cy, 0.455, 0.455, 0.135);
    let badge_a = 1.0 - smoothstep(-aa, aa, badge_d);
    if badge_a <= 0.001 {
        return [0.0; 4];
    }

    // Rich obsidian-navy -> deep cobalt -> electric teal diagonal gradient
    let diag = (0.55 * u + 0.45 * (1.0 - v)).clamp(0.0, 1.0);
    let mut bg_r = 12.0 + 14.0 * diag + 16.0 * (1.0 - v);
    let mut bg_g = 23.0 + 48.0 * diag + 26.0 * (1.0 - v);
    let mut bg_b = 54.0 + 96.0 * diag + 32.0 * u;

    // Soft cyan aurora glow in upper-right behind the velocity wing
    let glow_dx = u - 0.66;
    let glow_dy = v - 0.30;
    let glow = (-((glow_dx * glow_dx + glow_dy * glow_dy) / 0.16)).exp() * 0.42;
    bg_r += 24.0 * glow;
    bg_g += 172.0 * glow;
    bg_b += 245.0 * glow;

    // Subtle crisp glass inner rim along outer badge border
    let rim = smoothstep(-0.032, -0.008, badge_d) * (1.0 - smoothstep(-0.004, aa, badge_d));
    let rim_top = (1.15 - v).clamp(0.25, 1.0);
    bg_r += 90.0 * rim * rim_top;
    bg_g += 185.0 * rim * rim_top;
    bg_b += 255.0 * rim * rim_top;

    let mut col = [
        (bg_r / 255.0).clamp(0.0, 1.0),
        (bg_g / 255.0).clamp(0.0, 1.0),
        (bg_b / 255.0).clamp(0.0, 1.0),
        badge_a,
    ];

    // 2. Sculpted luminous folder card (back tab + sleek front body)
    let tab_d = sd_rounded_box(u - 0.355, v - 0.305, 0.165, 0.085, 0.042);
    let body_d = sd_rounded_box(u - 0.50, v - 0.555, 0.310, 0.225, 0.068);
    let folder_d = tab_d.min(body_d);

    // Subtle dark drop shadow under folder
    let sh_d = sd_rounded_box(u - 0.50, v - 0.585, 0.315, 0.225, 0.075);
    let sh_a = (1.0 - smoothstep(-0.04, 0.05, sh_d)) * 0.38 * badge_a;
    if sh_a > 0.001 {
        col = over(col, [0.02, 0.04, 0.10, sh_a]);
    }

    // Back folder tab (deeper sapphire-sky)
    let folder_a = (1.0 - smoothstep(-aa, aa, folder_d)) * badge_a;
    if folder_a > 0.001 {
        let fy = ((v - 0.24) / 0.54).clamp(0.0, 1.0);
        let fx = ((u - 0.19) / 0.62).clamp(0.0, 1.0);
        let fr = (22.0 + 38.0 * fx + 20.0 * (1.0 - fy)) / 255.0;
        let fg = (118.0 + 78.0 * (1.0 - fy) + 28.0 * fx) / 255.0;
        let fb = (228.0 + 27.0 * (1.0 - fy)) / 255.0;
        col = over(col, [fr, fg, fb, folder_a * 0.94]);

        // Front flap highlight panel (gives crisp 2-layer folder depth)
        let front_d = sd_rounded_box(u - 0.50, v - 0.585, 0.310, 0.195, 0.064);
        let front_a = (1.0 - smoothstep(-aa, aa, front_d)) * badge_a;
        if front_a > 0.001 {
            let f2y = ((v - 0.39) / 0.39).clamp(0.0, 1.0);
            let f2r = (36.0 + 48.0 * fx + 24.0 * (1.0 - f2y)) / 255.0;
            let f2g = (154.0 + 68.0 * (1.0 - f2y) + 18.0 * fx) / 255.0;
            let f2b = (246.0 + 9.0 * (1.0 - f2y)) / 255.0;
            // Delicate bright top crease line on front folder lip
            let lip = smoothstep(-0.024, -0.004, front_d)
                * (1.0 - smoothstep(-0.002, aa, front_d))
                * smoothstep(0.46, 0.38, v);
            col = over(
                col,
                [
                    (f2r + 0.30 * lip).clamp(0.0, 1.0),
                    (f2g + 0.22 * lip).clamp(0.0, 1.0),
                    (f2b + 0.10 * lip).clamp(0.0, 1.0),
                    front_a,
                ],
            );
        }
    }

    // 3. Bold aerodynamic "V" velocity wing chevron cutting cleanly across the folder
    // Left stroke: (0.295, 0.365) -> (0.480, 0.705)
    // Right speed-wing stroke: (0.480, 0.705) -> (0.745, 0.255) (extends cleanly past upper-right folder lip!)
    let v_left_d = sd_segment(u, v, 0.295, 0.365, 0.480, 0.705) - 0.064;
    let v_right_d = sd_segment(u, v, 0.480, 0.705, 0.745, 0.255) - 0.064;
    let v_d = v_left_d.min(v_right_d);

    // Crisp drop shadow directly under the V glyph for instant contrast at 16x16 and 256x256
    let vs_left = sd_segment(u, v - 0.030, 0.295, 0.365, 0.480, 0.705) - 0.068;
    let vs_right = sd_segment(u, v - 0.030, 0.480, 0.705, 0.745, 0.255) - 0.068;
    let vs_d = vs_left.min(vs_right);
    let vs_a = (1.0 - smoothstep(-0.015, 0.045, vs_d)) * 0.42 * badge_a;
    if vs_a > 0.001 {
        col = over(col, [0.02, 0.06, 0.16, vs_a]);
    }

    // Pure white left stroke + subtle ice-cyan sheen on soaring right wing tip
    let v_a = (1.0 - smoothstep(-aa, aa, v_d)) * badge_a;
    if v_a > 0.001 {
        let wing_tip = smoothstep(0.50, 0.76, u) * smoothstep(0.65, 0.24, v);
        let vr = 1.0 - 0.16 * wing_tip;
        let vg = 1.0 - 0.03 * wing_tip;
        let vb = 1.0;
        col = over(col, [vr, vg, vb, v_a]);
    }

    // Subtle speed accent dot/spark near right wing tip (visible at >= 24px, gently melts at 16px)
    let spark_d = sd_segment(u, v, 0.675, 0.560, 0.765, 0.420) - 0.024;
    let spark_a = (1.0 - smoothstep(-aa, aa, spark_d)) * 0.88 * badge_a;
    if spark_a > 0.001 {
        col = over(col, [0.74, 0.96, 1.0, spark_a]);
    }

    col
}

/// Renders the Velo icon at `size x size` RGBA8 with 4x4 supersampled anti-aliasing.
pub fn render_velo_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let inv = 1.0 / (size as f32);
    let aa = (0.75 * inv).max(0.0025);
    const SUB: u32 = 4;
    let sub_inv = 1.0 / (SUB as f32);
    let weight = 1.0 / ((SUB * SUB) as f32);

    for y in 0..size {
        for x in 0..size {
            // Premultiplied accumulation for clean alpha anti-aliasing at edges
            let mut pr = 0.0f32;
            let mut pg = 0.0f32;
            let mut pb = 0.0f32;
            let mut pa = 0.0f32;

            for sy in 0..SUB {
                let v = (y as f32 + (sy as f32 + 0.5) * sub_inv) * inv;
                for sx in 0..SUB {
                    let u = (x as f32 + (sx as f32 + 0.5) * sub_inv) * inv;
                    let c = sample_velo_icon(u, v, aa);
                    let a = c[3];
                    pr += c[0] * a * weight;
                    pg += c[1] * a * weight;
                    pb += c[2] * a * weight;
                    pa += a * weight;
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            if pa > 1e-5 {
                let unp = 1.0 / pa;
                rgba[idx] = ((pr * unp).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 1] = ((pg * unp).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 2] = ((pb * unp).clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[idx + 3] = (pa.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }

    rgba
}

/// Encodes `size x size` straight-RGBA pixels into a standard Win32 32-bit BGRA DIB icon entry
/// (`BITMAPINFOHEADER` + bottom-up BGRA XOR bitmap + bottom-up 1-bpp AND mask), usable both as
/// a PE `RT_ICON` resource payload and directly with Win32 `CreateIconFromResourceEx`.
pub fn encode_win32_icon_dib(rgba: &[u8], size: u32) -> Vec<u8> {
    let xor_bytes = (size as usize) * (size as usize) * 4;
    let and_stride = (size as usize).div_ceil(32) * 4;
    let and_bytes = and_stride * (size as usize);
    let mut out = Vec::with_capacity(40 + xor_bytes + and_bytes);

    // BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    out.extend_from_slice(&(xor_bytes as u32).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    // Bottom-up BGRA XOR pixels
    for y in (0..size as usize).rev() {
        for x in 0..size as usize {
            let idx = (y * (size as usize) + x) * 4;
            out.push(rgba[idx + 2]); // B
            out.push(rgba[idx + 1]); // G
            out.push(rgba[idx]); // R
            out.push(rgba[idx + 3]); // A
        }
    }

    // Bottom-up 1-bpp AND transparency mask (1 = transparent, 0 = opaque), 4-byte padded rows
    let mut row = vec![0u8; and_stride];
    for y in (0..size as usize).rev() {
        row.fill(0);
        for x in 0..size as usize {
            let a = rgba[(y * (size as usize) + x) * 4 + 3];
            if a < 128 {
                row[x / 8] |= 1u8 << (7 - (x % 8));
            }
        }
        out.extend_from_slice(&row);
    }

    out
}
