use std::collections::HashMap;
use std::fs;
use std::path::Path;

const MAX_MODEL_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TRIANGLES: usize = 120_000;

#[derive(Clone, Copy, Debug)]
struct Vec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl Vec3 {
    #[inline]
    fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline]
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    #[inline]
    fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    #[inline]
    fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    #[inline]
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }
    #[inline]
    fn norm(self) -> Self {
        let l = self.len();
        if l > 1e-12 {
            self.scale(1.0 / l)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }
    #[inline]
    fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

type Tri = [Vec3; 3];

/// Pre-normalized 3D mesh ready for instant interactive orbit rendering (Quick Look) or thumbnails.
pub struct MeshData {
    tris: Vec<Tri>,
    pub tri_count: usize,
}

pub fn is_native_3d_ext(ext_lower: &str) -> bool {
    matches!(ext_lower, "stl" | "obj" | "ply" | "glb")
}

/// Loads and normalizes a 3D mesh (`.stl`, `.obj`, `.ply`, `.glb`) into unit sphere coordinates.
pub fn load_mesh(path: &Path) -> Option<MeshData> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_MODEL_FILE_BYTES {
        return None;
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let data = fs::read(path).ok()?;
    let mut tris = match ext.as_str() {
        "stl" => parse_stl(&data)?,
        "obj" => parse_obj(&data)?,
        "ply" => parse_ply(&data)?,
        "glb" => parse_glb(&data)?,
        _ => return None,
    };

    tris.retain(|t| t[0].is_finite() && t[1].is_finite() && t[2].is_finite());
    if tris.is_empty() {
        return None;
    }

    // STL files are overwhelmingly Z-up (CAD / 3D printing); rotate to Y-up so models stand upright.
    if ext == "stl" {
        for tri in &mut tris {
            for v in tri.iter_mut() {
                *v = Vec3::new(v.x, v.z, -v.y);
            }
        }
    }

    let mut min_v = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max_v = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for tri in &tris {
        for v in tri {
            min_v.x = min_v.x.min(v.x);
            min_v.y = min_v.y.min(v.y);
            min_v.z = min_v.z.min(v.z);
            max_v.x = max_v.x.max(v.x);
            max_v.y = max_v.y.max(v.y);
            max_v.z = max_v.z.max(v.z);
        }
    }
    let center = min_v.add(max_v).scale(0.5);
    let radius = (max_v.sub(min_v).len() * 0.5).max(1e-6);
    let inv_r = 1.0 / radius;

    for tri in &mut tris {
        for v in tri.iter_mut() {
            *v = v.sub(center).scale(inv_r);
        }
    }

    let tri_count = tris.len();
    Some(MeshData { tris, tri_count })
}

/// Renders an already-loaded `MeshData` from any interactive yaw/pitch/zoom angle.
pub fn render_mesh_view(
    mesh: &MeshData,
    yaw_deg: f32,
    pitch_deg: f32,
    zoom: f32,
    width: usize,
    height: usize,
) -> Vec<u8> {
    rasterize_normalized_mesh(&mesh.tris, yaw_deg, pitch_deg, zoom, width, height)
}

/// Loads and studio-renders a 3D mesh (`.stl`, `.obj`, `.ply`, `.glb`) into an RGBA8 thumbnail.
pub fn render_3d_thumbnail(path: &Path, dim: usize) -> Option<(usize, usize, Vec<u8>)> {
    let mesh = load_mesh(path)?;
    let rgba = render_mesh_view(&mesh, 34.0, 24.0, 1.0, dim, dim);
    Some((dim, dim, rgba))
}

// ============================================================================
// STL Parser (Binary + ASCII)
// ============================================================================

fn parse_stl(data: &[u8]) -> Option<Vec<Tri>> {
    // Check exact binary STL size match first (some binary STLs begin with "solid " in header!)
    if data.len() >= 84 {
        let tri_count = u32::from_le_bytes(data[80..84].try_into().ok()?) as usize;
        let expected = 84usize.saturating_add(tri_count.saturating_mul(50));
        if tri_count > 0 && expected == data.len() {
            return parse_stl_binary(data, tri_count);
        }
    }
    // Try ASCII STL
    if let Ok(text) = std::str::from_utf8(data) {
        let tris = parse_stl_ascii(text);
        if !tris.is_empty() {
            return Some(tris);
        }
    }
    // Lenient binary fallback (truncated/padded trailing bytes)
    if data.len() >= 134 {
        let tri_count = u32::from_le_bytes(data[80..84].try_into().ok()?) as usize;
        let available = (data.len() - 84) / 50;
        let count = tri_count.min(available);
        if count > 0 {
            return parse_stl_binary(data, count);
        }
    }
    None
}

fn read_f32_le(b: &[u8]) -> f32 {
    f32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn parse_stl_binary(data: &[u8], tri_count: usize) -> Option<Vec<Tri>> {
    let step = (tri_count / MAX_TRIANGLES).max(1);
    let cap = (tri_count / step).min(MAX_TRIANGLES) + 1;
    let mut tris = Vec::with_capacity(cap);

    let mut i = 0;
    while i < tri_count && tris.len() < MAX_TRIANGLES {
        let off = 84 + i * 50;
        if off + 48 > data.len() {
            break;
        }
        // Bytes 0..12 are facet normal; vertices start at +12, +24, +36
        let v0 = Vec3::new(
            read_f32_le(&data[off + 12..]),
            read_f32_le(&data[off + 16..]),
            read_f32_le(&data[off + 20..]),
        );
        let v1 = Vec3::new(
            read_f32_le(&data[off + 24..]),
            read_f32_le(&data[off + 28..]),
            read_f32_le(&data[off + 32..]),
        );
        let v2 = Vec3::new(
            read_f32_le(&data[off + 36..]),
            read_f32_le(&data[off + 40..]),
            read_f32_le(&data[off + 44..]),
        );
        if v0.is_finite() && v1.is_finite() && v2.is_finite() {
            tris.push([v0, v1, v2]);
        }
        i += step;
    }
    Some(tris)
}

fn parse_stl_ascii(text: &str) -> Vec<Tri> {
    let mut tris = Vec::new();
    let mut buf = [Vec3::new(0.0, 0.0, 0.0); 3];
    let mut n = 0usize;

    for line in text.lines() {
        let t = line.trim_start();
        let tb = t.as_bytes();
        if tb.len() > 7 && tb[..6].eq_ignore_ascii_case(b"vertex") && tb[6].is_ascii_whitespace() {
            let mut parts = t[6..].split_whitespace();
            if let (Some(xs), Some(ys), Some(zs)) = (parts.next(), parts.next(), parts.next()) {
                if let (Ok(x), Ok(y), Ok(z)) =
                    (xs.parse::<f32>(), ys.parse::<f32>(), zs.parse::<f32>())
                {
                    let v = Vec3::new(x, y, z);
                    if v.is_finite() {
                        buf[n] = v;
                        n += 1;
                        if n == 3 {
                            tris.push(buf);
                            n = 0;
                            if tris.len() >= MAX_TRIANGLES {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    tris
}

// ============================================================================
// Wavefront OBJ Parser
// ============================================================================

fn parse_obj(data: &[u8]) -> Option<Vec<Tri>> {
    let text = std::str::from_utf8(data).ok()?;
    let mut verts: Vec<Vec3> = Vec::new();
    let mut tris: Vec<Tri> = Vec::new();
    let mut face_idx: Vec<usize> = Vec::with_capacity(8);

    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("v ") {
            let mut parts = rest.split_whitespace();
            if let (Some(xs), Some(ys), Some(zs)) = (parts.next(), parts.next(), parts.next()) {
                if let (Ok(x), Ok(y), Ok(z)) =
                    (xs.parse::<f32>(), ys.parse::<f32>(), zs.parse::<f32>())
                {
                    let v = Vec3::new(x, y, z);
                    if v.is_finite() {
                        verts.push(v);
                    }
                }
            }
        } else if let Some(rest) = t.strip_prefix("f ") {
            if tris.len() >= MAX_TRIANGLES {
                continue;
            }
            face_idx.clear();
            let vlen = verts.len() as isize;
            for tok in rest.split_whitespace() {
                let first = tok.split('/').next().unwrap_or("");
                if let Ok(raw) = first.parse::<isize>() {
                    let resolved = if raw > 0 {
                        raw - 1
                    } else if raw < 0 {
                        vlen + raw
                    } else {
                        continue;
                    };
                    if resolved >= 0 && (resolved as usize) < verts.len() {
                        face_idx.push(resolved as usize);
                    }
                }
            }
            // Fan triangulation for triangles, quads, and n-gons
            if face_idx.len() >= 3 {
                let v0 = verts[face_idx[0]];
                for w in face_idx[1..].windows(2) {
                    tris.push([v0, verts[w[0]], verts[w[1]]]);
                    if tris.len() >= MAX_TRIANGLES {
                        break;
                    }
                }
            }
        }
    }

    if tris.is_empty() {
        None
    } else {
        Some(tris)
    }
}

// ============================================================================
// PLY Parser (ASCII + Binary Little-Endian)
// ============================================================================

#[derive(Clone, Copy)]
enum PlyScalar {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl PlyScalar {
    fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn read_f32_le(self, b: &[u8]) -> Option<f32> {
        if b.len() < self.size() {
            return None;
        }
        Some(match self {
            Self::I8 => (b[0] as i8) as f32,
            Self::U8 => b[0] as f32,
            Self::I16 => i16::from_le_bytes([b[0], b[1]]) as f32,
            Self::U16 => u16::from_le_bytes([b[0], b[1]]) as f32,
            Self::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
            Self::U32 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
            Self::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Self::F64 => {
                f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
            }
        })
    }

    fn read_usize_le(self, b: &[u8]) -> Option<usize> {
        if b.len() < self.size() {
            return None;
        }
        let v = match self {
            Self::I8 => (b[0] as i8).max(0) as usize,
            Self::U8 => b[0] as usize,
            Self::I16 => i16::from_le_bytes([b[0], b[1]]).max(0) as usize,
            Self::U16 => u16::from_le_bytes([b[0], b[1]]) as usize,
            Self::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]).max(0) as usize,
            Self::U32 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize,
            Self::F32 | Self::F64 => return None,
        };
        Some(v)
    }
}

fn parse_ply(data: &[u8]) -> Option<Vec<Tri>> {
    // Locate "end_header\n" or "end_header\r\n"
    let header_end = data
        .windows(10)
        .position(|w| w == b"end_header")
        .map(|pos| {
            let mut p = pos + 10;
            if data.get(p) == Some(&b'\r') {
                p += 1;
            }
            if data.get(p) == Some(&b'\n') {
                p += 1;
            }
            p
        })?;
    let header = std::str::from_utf8(&data[..header_end]).ok()?;
    let body = &data[header_end..];

    let mut is_binary_le = false;
    let mut is_ascii = false;
    let mut vertex_count = 0usize;
    let mut face_count = 0usize;
    let mut cur_elem = "";
    let mut vert_props: Vec<(String, PlyScalar)> = Vec::new();
    let mut face_count_ty = PlyScalar::U8;
    let mut face_idx_ty = PlyScalar::I32;

    for line in header.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        match parts[0] {
            "format" if parts.len() >= 2 => {
                if parts[1] == "ascii" {
                    is_ascii = true;
                } else if parts[1] == "binary_little_endian" {
                    is_binary_le = true;
                }
            }
            "element" if parts.len() >= 3 => {
                cur_elem = parts[1];
                let count = parts[2].parse::<usize>().unwrap_or(0);
                if cur_elem == "vertex" {
                    vertex_count = count;
                } else if cur_elem == "face" {
                    face_count = count;
                }
            }
            "property" => {
                if cur_elem == "vertex" && parts.len() >= 3 && parts[1] != "list" {
                    if let Some(ty) = PlyScalar::from_name(parts[1]) {
                        vert_props.push((parts[2].to_string(), ty));
                    }
                } else if cur_elem == "face" && parts.len() >= 5 && parts[1] == "list" {
                    if let (Some(ct), Some(it)) = (
                        PlyScalar::from_name(parts[2]),
                        PlyScalar::from_name(parts[3]),
                    ) {
                        face_count_ty = ct;
                        face_idx_ty = it;
                    }
                }
            }
            _ => {}
        }
    }

    if vertex_count == 0 || face_count == 0 || (!is_ascii && !is_binary_le) {
        return None;
    }

    let x_col = vert_props.iter().position(|(n, _)| n == "x")?;
    let y_col = vert_props.iter().position(|(n, _)| n == "y")?;
    let z_col = vert_props.iter().position(|(n, _)| n == "z")?;

    let mut verts = Vec::with_capacity(vertex_count.min(400_000));
    let mut tris = Vec::new();

    if is_ascii {
        let text = std::str::from_utf8(body).ok()?;
        let mut lines = text.lines();
        for _ in 0..vertex_count {
            let line = lines.next()?;
            let cols: Vec<&str> = line.split_whitespace().collect();
            let x = cols.get(x_col)?.parse::<f32>().ok()?;
            let y = cols.get(y_col)?.parse::<f32>().ok()?;
            let z = cols.get(z_col)?.parse::<f32>().ok()?;
            verts.push(Vec3::new(x, y, z));
        }
        let mut fidx = Vec::with_capacity(8);
        for _ in 0..face_count {
            if tris.len() >= MAX_TRIANGLES {
                break;
            }
            let Some(line) = lines.next() else { break };
            let mut parts = line.split_whitespace();
            let n = parts
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            fidx.clear();
            for tok in parts.take(n) {
                if let Ok(idx) = tok.parse::<usize>() {
                    if idx < verts.len() {
                        fidx.push(idx);
                    }
                }
            }
            if fidx.len() >= 3 {
                let v0 = verts[fidx[0]];
                for w in fidx[1..].windows(2) {
                    tris.push([v0, verts[w[0]], verts[w[1]]]);
                    if tris.len() >= MAX_TRIANGLES {
                        break;
                    }
                }
            }
        }
    } else {
        // Binary little-endian PLY
        let mut off = 0usize;
        let mut prop_offsets = Vec::with_capacity(vert_props.len());
        let mut stride = 0usize;
        for (_, ty) in &vert_props {
            prop_offsets.push((stride, *ty));
            stride += ty.size();
        }
        if stride == 0 || vertex_count.saturating_mul(stride) > body.len() {
            return None;
        }
        let (x_off, x_ty) = prop_offsets[x_col];
        let (y_off, y_ty) = prop_offsets[y_col];
        let (z_off, z_ty) = prop_offsets[z_col];

        for _ in 0..vertex_count {
            let row = &body[off..off + stride];
            let x = x_ty.read_f32_le(&row[x_off..])?;
            let y = y_ty.read_f32_le(&row[y_off..])?;
            let z = z_ty.read_f32_le(&row[z_off..])?;
            verts.push(Vec3::new(x, y, z));
            off += stride;
        }

        let mut fidx = Vec::with_capacity(8);
        let step = (face_count / MAX_TRIANGLES).max(1);
        for fi in 0..face_count {
            if off + face_count_ty.size() > body.len() {
                break;
            }
            let n = face_count_ty.read_usize_le(&body[off..])?;
            off += face_count_ty.size();
            let Some(bytes_needed) = n.checked_mul(face_idx_ty.size()) else {
                break;
            };
            let Some(end_off) = off.checked_add(bytes_needed) else {
                break;
            };
            if end_off > body.len() {
                break;
            }
            if fi % step == 0 && tris.len() < MAX_TRIANGLES && n >= 3 {
                fidx.clear();
                for k in 0..n {
                    let p = off + k * face_idx_ty.size();
                    if let Some(idx) = face_idx_ty.read_usize_le(&body[p..]) {
                        if idx < verts.len() {
                            fidx.push(idx);
                        }
                    }
                }
                if fidx.len() >= 3 {
                    let v0 = verts[fidx[0]];
                    for w in fidx[1..].windows(2) {
                        tris.push([v0, verts[w[0]], verts[w[1]]]);
                        if tris.len() >= MAX_TRIANGLES {
                            break;
                        }
                    }
                }
            }
            off += bytes_needed;
        }
    }

    if tris.is_empty() {
        None
    } else {
        Some(tris)
    }
}

// ============================================================================
// Binary glTF 2.0 (.glb) Parser with minimal zero-dependency JSON reader
// ============================================================================

#[derive(Debug)]
#[allow(dead_code)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(HashMap<String, JsonVal>),
}

impl JsonVal {
    fn as_obj(&self) -> Option<&HashMap<String, JsonVal>> {
        match self {
            JsonVal::Obj(m) => Some(m),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            JsonVal::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn as_usize(&self) -> Option<usize> {
        match self {
            JsonVal::Num(n) if n.is_finite() && *n >= 0.0 && *n <= (u32::MAX as f64) => {
                Some(*n as usize)
            }
            _ => None,
        }
    }
    fn get(&self, key: &str) -> Option<&JsonVal> {
        self.as_obj()?.get(key)
    }
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn parse_val(&mut self, depth: usize) -> Option<JsonVal> {
        if depth > 48 {
            return None;
        }
        self.skip_ws();
        let ch = *self.b.get(self.i)?;
        match ch {
            b'{' => self.parse_obj(depth + 1),
            b'[' => self.parse_arr(depth + 1),
            b'"' => self.parse_str().map(JsonVal::Str),
            b't' if self.b[self.i..].starts_with(b"true") => {
                self.i += 4;
                Some(JsonVal::Bool(true))
            }
            b'f' if self.b[self.i..].starts_with(b"false") => {
                self.i += 5;
                Some(JsonVal::Bool(false))
            }
            b'n' if self.b[self.i..].starts_with(b"null") => {
                self.i += 4;
                Some(JsonVal::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_num().map(JsonVal::Num),
            _ => None,
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        if *self.b.get(self.i)? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                return Some(out);
            }
            if c == b'\\' {
                let esc = *self.b.get(self.i)?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        if self.i + 4 <= self.b.len() {
                            self.i += 4;
                        }
                        out.push('?');
                    }
                    other => out.push(other as char),
                }
            } else {
                out.push(c as char);
            }
        }
        None
    }

    fn parse_num(&mut self) -> Option<f64> {
        let start = self.i;
        if self.b.get(self.i) == Some(&b'-') {
            self.i += 1;
        }
        while self.i < self.b.len()
            && matches!(
                self.b[self.i],
                b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-'
            )
        {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).ok()?;
        s.parse::<f64>().ok()
    }

    fn parse_arr(&mut self, depth: usize) -> Option<JsonVal> {
        self.i += 1; // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            if *self.b.get(self.i)? == b']' {
                self.i += 1;
                return Some(JsonVal::Arr(items));
            }
            items.push(self.parse_val(depth)?);
            self.skip_ws();
            match *self.b.get(self.i)? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(JsonVal::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Option<JsonVal> {
        self.i += 1; // '{'
        let mut map = HashMap::new();
        loop {
            self.skip_ws();
            if *self.b.get(self.i)? == b'}' {
                self.i += 1;
                return Some(JsonVal::Obj(map));
            }
            let key = self.parse_str()?;
            self.skip_ws();
            if *self.b.get(self.i)? != b':' {
                return None;
            }
            self.i += 1;
            let val = self.parse_val(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match *self.b.get(self.i)? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(JsonVal::Obj(map));
                }
                _ => return None,
            }
        }
    }
}

fn parse_glb(data: &[u8]) -> Option<Vec<Tri>> {
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return None;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
    if version != 2 {
        return None;
    }

    let mut pos = 12usize;
    let mut json_slice: Option<&[u8]> = None;
    let mut bin_slice: Option<&[u8]> = None;

    while pos + 8 <= data.len() {
        let chunk_len = u32::from_le_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let chunk_type = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().ok()?);
        pos += 8;
        if pos + chunk_len > data.len() {
            break;
        }
        if chunk_type == 0x4E4F_534A {
            // "JSON"
            json_slice = Some(&data[pos..pos + chunk_len]);
        } else if chunk_type == 0x004E_4942 {
            // "BIN\0"
            bin_slice = Some(&data[pos..pos + chunk_len]);
        }
        pos += chunk_len;
    }

    let json_bytes = json_slice?;
    let bin = bin_slice?;
    let mut parser = JsonParser {
        b: json_bytes,
        i: 0,
    };
    let root = parser.parse_val(0)?;

    let accessors = root.get("accessors")?.as_arr()?;
    let buffer_views = root.get("bufferViews")?.as_arr()?;
    let meshes = root.get("meshes")?.as_arr()?;

    let mut tris = Vec::new();

    for mesh in meshes {
        let Some(primitives) = mesh.get("primitives").and_then(JsonVal::as_arr) else {
            continue;
        };
        for prim in primitives {
            if tris.len() >= MAX_TRIANGLES {
                break;
            }
            // Only standard TRIANGLES mode (default 4)
            let mode = prim.get("mode").and_then(JsonVal::as_usize).unwrap_or(4);
            if mode != 4 {
                continue;
            }
            let Some(pos_acc_idx) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(JsonVal::as_usize)
            else {
                continue;
            };
            let Some(pos_acc) = accessors.get(pos_acc_idx) else {
                continue;
            };
            let Some(pos_bv_idx) = pos_acc.get("bufferView").and_then(JsonVal::as_usize) else {
                continue;
            };
            let Some(pos_bv) = buffer_views.get(pos_bv_idx) else {
                continue;
            };
            let comp_ty = pos_acc.get("componentType").and_then(JsonVal::as_usize)?;
            if comp_ty != 5126 {
                // FLOAT
                continue;
            }
            let v_count = pos_acc.get("count").and_then(JsonVal::as_usize)?;
            let bv_off = pos_bv
                .get("byteOffset")
                .and_then(JsonVal::as_usize)
                .unwrap_or(0);
            let acc_off = pos_acc
                .get("byteOffset")
                .and_then(JsonVal::as_usize)
                .unwrap_or(0);
            let stride = pos_bv
                .get("byteStride")
                .and_then(JsonVal::as_usize)
                .unwrap_or(12)
                .max(12);
            let base = bv_off.checked_add(acc_off)?;

            let mut verts = Vec::with_capacity(v_count.min(400_000));
            for vi in 0..v_count {
                let Some(off) = vi.checked_mul(stride).and_then(|d| base.checked_add(d)) else {
                    break;
                };
                if off.checked_add(12).is_none_or(|end| end > bin.len()) {
                    break;
                }
                verts.push(Vec3::new(
                    read_f32_le(&bin[off..]),
                    read_f32_le(&bin[off + 4..]),
                    read_f32_le(&bin[off + 8..]),
                ));
            }
            if verts.len() < 3 {
                continue;
            }

            if let Some(idx_acc_idx) = prim.get("indices").and_then(JsonVal::as_usize) {
                let Some(idx_acc) = accessors.get(idx_acc_idx) else {
                    continue;
                };
                let Some(idx_bv_idx) = idx_acc.get("bufferView").and_then(JsonVal::as_usize) else {
                    continue;
                };
                let Some(idx_bv) = buffer_views.get(idx_bv_idx) else {
                    continue;
                };
                let i_comp = idx_acc.get("componentType").and_then(JsonVal::as_usize)?;
                let i_count = idx_acc.get("count").and_then(JsonVal::as_usize)?;
                let i_elem = match i_comp {
                    5121 => 1usize, // u8
                    5123 => 2usize, // u16
                    5125 => 4usize, // u32
                    _ => continue,
                };
                let Some(i_base) = idx_bv
                    .get("byteOffset")
                    .and_then(JsonVal::as_usize)
                    .unwrap_or(0)
                    .checked_add(
                        idx_acc
                            .get("byteOffset")
                            .and_then(JsonVal::as_usize)
                            .unwrap_or(0),
                    )
                else {
                    continue;
                };

                let tri_total = i_count / 3;
                let step = (tri_total / MAX_TRIANGLES).max(1);
                let mut t = 0usize;
                while t < tri_total && tris.len() < MAX_TRIANGLES {
                    let read_idx = |k: usize| -> Option<usize> {
                        let o = k.checked_mul(i_elem).and_then(|d| i_base.checked_add(d))?;
                        if o.checked_add(i_elem)? > bin.len() {
                            return None;
                        }
                        Some(match i_elem {
                            1 => bin[o] as usize,
                            2 => u16::from_le_bytes([bin[o], bin[o + 1]]) as usize,
                            4 => u32::from_le_bytes([bin[o], bin[o + 1], bin[o + 2], bin[o + 3]])
                                as usize,
                            _ => return None,
                        })
                    };
                    if let (Some(a), Some(b), Some(c)) =
                        (read_idx(t * 3), read_idx(t * 3 + 1), read_idx(t * 3 + 2))
                    {
                        if a < verts.len() && b < verts.len() && c < verts.len() {
                            tris.push([verts[a], verts[b], verts[c]]);
                        }
                    }
                    t += step;
                }
            } else {
                // Non-indexed triangle list
                let tri_total = verts.len() / 3;
                let step = (tri_total / MAX_TRIANGLES).max(1);
                let mut t = 0usize;
                while t < tri_total && tris.len() < MAX_TRIANGLES {
                    tris.push([verts[t * 3], verts[t * 3 + 1], verts[t * 3 + 2]]);
                    t += step;
                }
            }
        }
    }

    if tris.is_empty() {
        None
    } else {
        Some(tris)
    }
}

// ============================================================================
// Pure-Rust Z-Buffer Studio 3D Software Rasterizer
// ============================================================================

fn rasterize_normalized_mesh(
    tris: &[Tri],
    yaw_deg: f32,
    pitch_deg: f32,
    zoom: f32,
    width: usize,
    height: usize,
) -> Vec<u8> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let mut rgba = vec![0u8; width * height * 4];
    let mut zbuf = vec![f32::INFINITY; width * height];

    // Subtle dark studio gradient background
    for y in 0..height {
        let t = y as f32 / (height.max(1) as f32);
        let r = (24.0 * (1.0 - t) + 14.0 * t) as u8;
        let g = (29.0 * (1.0 - t) + 18.0 * t) as u8;
        let b = (39.0 * (1.0 - t) + 26.0 * t) as u8;
        for x in 0..width {
            let idx = (y * width + x) * 4;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }

    // Camera rotation (yaw, pitch)
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.clamp(-85.0, 85.0).to_radians();
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();

    let transform = |p: Vec3| -> Vec3 {
        // Rotate around Y (yaw)
        let x1 = p.x * cy + p.z * sy;
        let y1 = p.y;
        let z1 = -p.x * sy + p.z * cy;
        // Rotate around X (pitch)
        let x2 = x1;
        let y2 = y1 * cp - z1 * sp;
        let z2 = y1 * sp + z1 * cp;
        Vec3::new(x2, y2, z2)
    };

    // Studio lighting directions (in view space, camera looks along -Z from +Z)
    let key_light = Vec3::new(0.58, 0.70, 0.42).norm();
    let fill_light = Vec3::new(-0.72, 0.25, 0.65).norm();
    let rim_light = Vec3::new(-0.20, 0.55, -0.80).norm();
    let view_dir = Vec3::new(0.0, 0.0, 1.0);
    let half_vec = key_light.add(view_dir).norm();

    let cam_dist = 3.2_f32;
    let focal = (width.min(height) as f32) * 1.16 * zoom.clamp(0.4, 3.0);
    let half_w = width as f32 * 0.5;
    let half_h = height as f32 * 0.5;

    let project = |p: Vec3| -> (f32, f32, f32) {
        let z = (cam_dist - p.z).max(0.25);
        let sx = half_w + (p.x / z) * focal;
        let sy = half_h - (p.y / z) * focal;
        (sx, sy, z)
    };

    let edge = |ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32| -> f32 {
        (px - ax) * (by - ay) - (py - ay) * (bx - ax)
    };

    for tri in tris {
        let p0 = transform(tri[0]);
        let p1 = transform(tri[1]);
        let p2 = transform(tri[2]);

        let raw_n = p1.sub(p0).cross(p2.sub(p0));
        if raw_n.len() < 1e-10 {
            continue;
        }
        // Two-sided normal so models with inverted winding still shade beautifully
        let mut n = raw_n.norm();
        if n.z < 0.0 {
            n = n.scale(-1.0);
        }

        let (x0, y0, z0) = project(p0);
        let (x1, y1, z1) = project(p1);
        let (x2, y2, z2) = project(p2);

        let area = edge(x0, y0, x1, y1, x2, y2);
        if area.abs() < 1e-4 {
            continue;
        }

        // Studio clay/ceramic shader: cool silver-blue tint + key/fill/rim + specular
        let diff_key = n.dot(key_light).max(0.0);
        let diff_fill = n.dot(fill_light).max(0.0);
        let diff_rim = n.dot(rim_light).max(0.0);
        let hemi = 0.22 + 0.14 * (n.y * 0.5 + 0.5);
        let spec = n.dot(half_vec).max(0.0).powi(18) * 0.34;

        let cr = (0.72 * (hemi + 0.72 * diff_key + 0.22 * diff_fill) + 0.14 * diff_rim + spec)
            .clamp(0.0, 1.0);
        let cg = (0.81 * (hemi + 0.72 * diff_key + 0.26 * diff_fill) + 0.22 * diff_rim + spec)
            .clamp(0.0, 1.0);
        let cb = (0.93 * (hemi + 0.68 * diff_key + 0.34 * diff_fill) + 0.28 * diff_rim + spec)
            .clamp(0.0, 1.0);
        let col = [(cr * 255.0) as u8, (cg * 255.0) as u8, (cb * 255.0) as u8];

        let min_x = x0.min(x1).min(x2).floor().max(0.0) as usize;
        let max_x = x0.max(x1).max(x2).ceil().min((width - 1) as f32) as usize;
        let min_y = y0.min(y1).min(y2).floor().max(0.0) as usize;
        let max_y = y0.max(y1).max(y2).ceil().min((height - 1) as f32) as usize;
        if min_x > max_x || min_y > max_y {
            continue;
        }

        let inv_area = 1.0 / area;
        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge(x1, y1, x2, y2, fx, fy) * inv_area;
                let w1 = edge(x2, y2, x0, y0, fx, fy) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    let z = w0 * z0 + w1 * z1 + w2 * z2;
                    let idx = py * width + px;
                    if z < zbuf[idx] {
                        zbuf[idx] = z;
                        let p = idx * 4;
                        rgba[p] = col[0];
                        rgba[p + 1] = col[1];
                        rgba[p + 2] = col[2];
                        rgba[p + 3] = 255;
                    }
                }
            }
        }
    }

    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_bright_pixels(rgba: &[u8]) -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 55 || px[1] > 65 || px[2] > 80)
            .count()
    }

    #[test]
    fn test_render_binary_stl_cube() {
        let dir = std::env::temp_dir().join("velo_test_3d_stl");
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("cube.stl");

        // Build a valid 12-triangle binary STL unit cube
        let verts = [
            [-1.0_f32, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [1.0, 1.0, -1.0],
            [-1.0, 1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, 1.0],
            [-1.0, 1.0, 1.0],
        ];
        let faces = [
            [0, 1, 2],
            [0, 2, 3],
            [4, 6, 5],
            [4, 7, 6],
            [0, 4, 5],
            [0, 5, 1],
            [2, 6, 7],
            [2, 7, 3],
            [0, 3, 7],
            [0, 7, 4],
            [1, 5, 6],
            [1, 6, 2],
        ];
        let mut bytes = vec![0u8; 80];
        bytes.extend_from_slice(&(faces.len() as u32).to_le_bytes());
        for f in faces {
            bytes.extend_from_slice(&[0u8; 12]); // normal
            for idx in f {
                for c in verts[idx] {
                    bytes.extend_from_slice(&c.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&[0u8; 2]); // attr
        }
        fs::write(&path, bytes).unwrap();

        let (w, h, rgba) = render_3d_thumbnail(&path, 128).expect("render binary STL");
        assert_eq!((w, h), (128, 128));
        assert!(
            count_bright_pixels(&rgba) > 1500,
            "cube should cover central pixels"
        );

        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn test_render_obj_ply_and_glb_v2() {
        let dir = std::env::temp_dir().join("velo_test_3d_formats");
        let _ = fs::create_dir_all(&dir);

        // 1. Wavefront OBJ with quad face
        let obj_path = dir.join("quad.obj");
        fs::write(
            &obj_path,
            "v -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nf 1 2 3 4\n",
        )
        .unwrap();
        let (_, _, obj_rgba) = render_3d_thumbnail(&obj_path, 96).expect("render OBJ");
        assert!(count_bright_pixels(&obj_rgba) > 800);

        // 2. ASCII PLY tetrahedron
        let ply_path = dir.join("tetra.ply");
        fs::write(
            &ply_path,
            "ply\nformat ascii 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\nelement face 2\nproperty list uchar int vertex_indices\nend_header\n-1 -1 0\n1 -1 0\n0 1 0\n0 0 1\n3 0 1 2\n3 0 1 3\n",
        )
        .unwrap();
        let (_, _, ply_rgba) = render_3d_thumbnail(&ply_path, 96).expect("render PLY");
        assert!(count_bright_pixels(&ply_rgba) > 500);

        // 3. Binary glTF 2.0 (.glb) triangle
        let glb_path = dir.join("tri.glb");
        let mut bin = Vec::new();
        for f in [-1.0_f32, -1.0, 0.0, 1.0, -1.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let mut json = br#"{"asset":{"version":"2.0"},"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36}]}"#.to_vec();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let total_len = (12 + 8 + json.len() + 8 + bin.len()) as u32;
        let mut glb = Vec::new();
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&total_len.to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        fs::write(&glb_path, glb).unwrap();

        let (_, _, glb_rgba) = render_3d_thumbnail(&glb_path, 96).expect("render GLB");
        assert!(count_bright_pixels(&glb_rgba) > 400);

        let _ = fs::remove_file(&obj_path);
        let _ = fs::remove_file(&ply_path);
        let _ = fs::remove_file(&glb_path);
        let _ = fs::remove_dir(&dir);
    }

    #[test]
    fn test_malformed_utf8_stl_and_huge_ply_face_do_not_panic_or_hang() {
        // CJK bytes spanning index 6 in ASCII STL must never panic on UTF-8 boundary
        let tris = parse_stl_ascii(
            "solid a測試測試\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendsolid\n",
        );
        assert_eq!(tris.len(), 1);

        // Corrupt PLY claiming 10^15 indices on a single short line must exit immediately
        let bad_ply = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n999999999999999 0 1 2\n";
        let ply_tris = parse_ply(bad_ply).unwrap_or_default();
        assert_eq!(ply_tris.len(), 1);

        // Zero-dimension render returns empty safely
        assert!(rasterize_normalized_mesh(&tris, 0.0, 0.0, 1.0, 0, 64).is_empty());
    }
}
