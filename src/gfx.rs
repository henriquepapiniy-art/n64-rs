//! Primeira etapa do vídeo: interpreta a display list F3DEX2 por alto nível (HLE).
//!
//! Faz: matrizes, vértices, triângulos com cor lisa/interpolada, Z-buffer e
//! retângulos preenchidos. Ainda não faz: texturas, retângulos texturizados,
//! luzes reais, combinador de cores, transparência e recorte no plano próximo.

type Mtx = [[f32; 4]; 4];

/// Descritor de tile do RDP: endereço na TMEM e tamanho em texels.
#[derive(Clone, Copy, Default)]
struct Tile {
    tmem: usize,
    w: usize,
    h: usize,
    /// Formato (0 RGBA, 2 CI, 3 IA, 4 I) e tamanho do texel (0=4b, 1=8b, 2=16b, 3=32b).
    fmt: u32,
    size: u32,
    pal: usize,
}

const IDENTITY: Mtx = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

const G_ZBUFFER: u32 = 0x1;
const G_CULL_FRONT: u32 = 0x200;
const G_CULL_BACK: u32 = 0x400;
const G_LIGHTING: u32 = 0x2_0000;

#[derive(Clone, Copy, Default)]
struct Vertex {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
    color: [f32; 3],
    /// Coordenadas de textura em texels.
    tu: f32,
    tv: f32,
}

pub struct Gfx {
    segments: [u32; 16],
    modelview: Vec<Mtx>,
    projection: Mtx,
    viewport: [f32; 4], // escala x, escala y, centro x, centro y
    vertices: [Vertex; 64],
    geometry: u32,
    cimg: usize,
    cimg_width: usize,
    cimg_size: u32,
    zimg: usize,
    scissor: [i32; 4],
    fill: u32,
    prim: [u8; 4],
    cycle_type: u32,
    depth: Vec<f32>,
    /// Diagnóstico.
    pub triangles: u64,
    pub rects: u64,
    pub textured: u64,
    pub cmds: [u64; 256],
    pub tex_on: bool,
    pub d7: std::collections::BTreeMap<u32, u32>,
    pub log_rdp: Vec<(u32, u32)>,
    pub red_by_src: [u64; 4],
    pub red_by_tile: [u64; 8],
    cur_tile: usize,
    src: usize,
    pub tile_dbg: (usize, usize, usize, u32),
    pub geom_last: u32,
    tex_addr: usize,
    tex_bits: u32,
    tmem: Vec<u8>,
    tiles: [Tile; 8],
    tex_tile: usize,
    tlut: usize,
}

fn be16(m: &[u8], a: usize) -> u16 {
    m.get(a..a + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}

fn be32(m: &[u8], a: usize) -> u32 {
    m.get(a..a + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn mul(a: &Mtx, b: &Mtx) -> Mtx {
    let mut r = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

impl Default for Gfx {
    fn default() -> Self {
        Self::new()
    }
}

impl Gfx {
    pub fn new() -> Self {
        Gfx {
            segments: [0; 16],
            modelview: vec![IDENTITY],
            projection: IDENTITY,
            viewport: [160.0, 120.0, 160.0, 120.0],
            vertices: [Vertex::default(); 64],
            geometry: 0,
            cimg: 0,
            cimg_width: 320,
            cimg_size: 2,
            zimg: usize::MAX,
            scissor: [0, 0, 320, 240],
            fill: 0,
            prim: [255; 4],
            cycle_type: 0,
            depth: vec![f32::MAX; 640 * 480],
            triangles: 0,
            rects: 0,
            textured: 0,
            cmds: [0; 256],
            tex_on: false,
            d7: Default::default(),
            log_rdp: Vec::new(),
            red_by_src: [0; 4],
            red_by_tile: [0; 8],
            cur_tile: 0,
            src: 0,
            tile_dbg: (0, 0, 0, 0),
            geom_last: 0,
            tex_addr: 0,
            tex_bits: 0,
            tmem: vec![0; 4096],
            tiles: [Tile::default(); 8],
            tex_tile: 0,
            tlut: 0x800,
        }
    }

    /// Lê um texel do tile: RGBA16 direto, ou CI4/CI8 pela paleta da TMEM.
    fn texel(&self, tl: Tile, u: usize, v: usize) -> u16 {
        let tm = |o: usize| self.tmem[o & 0xFFF];
        match (tl.fmt, tl.size) {
            (2, 0) => {
                // CI4: dois texels por byte, linha de w/2 bytes
                let byte = tm(tl.tmem + v * (tl.w / 2) + u / 2);
                let nib = if u & 1 == 0 { byte >> 4 } else { byte & 0xF } as usize;
                let idx = tl.pal * 16 + nib;
                let o = self.tlut + idx * 2;
                u16::from_be_bytes([tm(o), tm(o + 1)])
            }
            (2, 1) => {
                // CI8: um byte por texel
                let idx = tm(tl.tmem + v * tl.w + u) as usize;
                let o = self.tlut + idx * 2;
                u16::from_be_bytes([tm(o), tm(o + 1)])
            }
            _ => {
                let o = tl.tmem + (v * tl.w + u) * 2;
                u16::from_be_bytes([tm(o), tm(o + 1)])
            }
        }
    }

    pub fn tile_info(&self, t: usize) -> (usize, usize, usize) {
        (self.tiles[t].w, self.tiles[t].h, self.tiles[t].tmem + ((self.tiles[t].fmt as usize) << 20) + ((self.tiles[t].size as usize) << 24))
    }

    fn addr(&self, a: u32) -> usize {
        (self.segments[((a >> 24) & 0xF) as usize].wrapping_add(a & 0x00FF_FFFF) & 0x007F_FFFF) as usize
    }

    /// Executa uma tarefa gráfica a partir do ponteiro da display list.
    pub fn run(&mut self, ram: &mut [u8], start: u32) {
        let mut pc = (start & 0x007F_FFFF) as usize;
        let mut stack: Vec<usize> = Vec::new();
        let mut half1 = 0u32;
        self.modelview = vec![IDENTITY];
        // Limite de segurança contra listas corrompidas.
        for _ in 0..200_000 {
            let w0 = be32(ram, pc);
            let w1 = be32(ram, pc + 4);
            pc += 8;
            self.cmds[(w0 >> 24) as usize] += 1;
            if (0xE0..=0xFF).contains(&(w0 >> 24)) && self.log_rdp.len() < 400 {
                self.log_rdp.push((w0, w1));
            }
            match w0 >> 24 {
                0xE4 => {
                    // TEXTURE_RECTANGLE: 128 bits (quatro palavras de 32)
                    let w2 = be32(ram, pc);
                    let w3 = be32(ram, pc + 4);
                    pc += 8;
                    self.texrect(ram, w0, w1, w2, w3);
                }
                0x01 => self.load_vertices(ram, w0, w1),
                0x04 => pc = self.addr(half1),
                0x05 => self.triangle(ram, w0),
                0x06 | 0x07 => {
                    self.triangle(ram, w0);
                    self.triangle(ram, w1);
                }
                0xD8 => {
                    for _ in 0..(w1 / 64) {
                        if self.modelview.len() > 1 {
                            self.modelview.pop();
                        }
                    }
                }
                0xD7 => {
                    self.tex_tile = ((w0 >> 8) & 7) as usize;
                    self.tex_on = w0 & 2 != 0; // G_TEXTURE_ON = 0x2 (visto no jogo: 0002 liga, 0000 desliga)
                    self.d7.insert(w0 & 0xFFFF, w1);
                }
                0xD9 => {
                    self.geometry = (self.geometry & w0 & 0x00FF_FFFF) | w1;
                    self.geom_last = self.geometry;
                }
                0xDA => self.matrix(ram, w0, w1),
                0xDB => {
                    if (w0 >> 16) & 0xFF == 6 {
                        self.segments[((w0 & 0xFFFF) / 4) as usize & 0xF] = w1 & 0x00FF_FFFF;
                    }
                }
                0xDC => {
                    if w0 & 0xFF == 8 {
                        let a = self.addr(w1);
                        let s = |o: usize| be16(ram, a + o) as i16 as f32 / 4.0;
                        self.viewport = [s(0), s(2), s(8), s(10)];
                    }
                }
                0xDE => {
                    if (w0 >> 16) & 1 == 0 && stack.len() < 32 {
                        stack.push(pc);
                    }
                    pc = self.addr(w1);
                }
                0xDF => match stack.pop() {
                    Some(p) => pc = p,
                    None => break,
                },
                0xE1 => half1 = w1,
                0xE3 => {
                    let len = (w0 & 0xFF) + 1;
                    let shift = 32u32.wrapping_sub((w0 >> 8) & 0xFF).wrapping_sub(len);
                    if shift == 20 {
                        self.cycle_type = (w1 >> 20) & 3;
                    }
                }
                0xEF => self.cycle_type = (w0 >> 20) & 3,
                0xED => {
                    self.scissor = [
                        (((w0 >> 12) & 0xFFF) >> 2) as i32,
                        ((w0 & 0xFFF) >> 2) as i32,
                        (((w1 >> 12) & 0xFFF) >> 2) as i32,
                        ((w1 & 0xFFF) >> 2) as i32,
                    ];
                }
                0xFD => {
                    self.tex_addr = self.addr(w1);
                    self.tex_bits = (w0 >> 19) & 3;
                }
                0xF5 => {
                    // SETTILE: endereço na TMEM em unidades de 8 bytes (bits 0..8); tile em w1 bits 24..26
                    let t = ((w1 >> 24) & 7) as usize;
                    self.tiles[t].tmem = ((w0 & 0x1FF) * 8) as usize;
                    self.tiles[t].fmt = (w0 >> 21) & 7;
                    self.tiles[t].size = (w0 >> 19) & 3;
                    self.tiles[t].pal = ((w1 >> 20) & 0xF) as usize;
                }
                0xF0 => {
                    // LOADTLUT: copia a paleta (até 256 cores RGBA16) para a TMEM do tile
                    let t = ((w1 >> 24) & 7) as usize;
                    let dst = self.tiles[t].tmem;
                    self.tlut = dst;
                    let n = (512usize).min(4096 - dst);
                    let src = self.tex_addr;
                    if let Some(b) = ram.get(src..src + n) {
                        let b = b.to_vec();
                        self.tmem[dst..dst + n].copy_from_slice(&b);
                    }
                }
                0xF2 => {
                    // SETTILESIZE: coordenadas em 10.2 (texels = valor >> 2)
                    let uls = ((w0 >> 12) & 0xFFF) >> 2;
                    let ult = (w0 & 0xFFF) >> 2;
                    let lrs = ((w1 >> 12) & 0xFFF) >> 2;
                    let lrt = (w1 & 0xFFF) >> 2;
                    let t = ((w1 >> 24) & 7) as usize;
                    self.tiles[t].w = (lrs.saturating_sub(uls) + 1) as usize;
                    self.tiles[t].h = (lrt.saturating_sub(ult) + 1) as usize;
                    self.tile_dbg = (self.tiles[t].w, self.tiles[t].h, self.tiles[t].tmem, w0);
                }
                0xF3 | 0xF4 => {
                    // RGBA16 apenas. LOADBLOCK (F3): lrs = número de texels - 1 (campo do comando).
                    // LOADTILE (F4): tamanho vem do tile (SETTILESIZE).
                    if self.tex_bits == 2 {
                        let t = ((w1 >> 24) & 7) as usize;
                        let dst = self.tiles[t].tmem;
                        let n = if w0 >> 24 == 0xF3 {
                            ((((w1 >> 12) & 0xFFF) as usize + 1) * 2).min(4096)
                        } else {
                            (self.tiles[t].w * self.tiles[t].h * 2).min(4096)
                        }
                        .min(4096 - dst);
                        let src = self.tex_addr;
                        if let Some(b) = ram.get(src..src + n) {
                            let b = b.to_vec();
                            self.tmem[dst..dst + n].copy_from_slice(&b);
                        }
                    }
                }
                0xF6 => self.fill_rect(ram, w0, w1),
                0xF7 => self.fill = w1,
                0xFA => self.prim = w1.to_be_bytes(),
                0xFE => self.zimg = self.addr(w1),
                0xFF => {
                    self.cimg = self.addr(w1);
                    self.cimg_width = (w0 & 0xFFF) as usize + 1;
                    self.cimg_size = (w0 >> 19) & 3;
                }
                _ => {}
            }
        }
    }

    fn matrix(&mut self, ram: &[u8], w0: u32, w1: u32) {
        let a = self.addr(w1);
        let mut m = IDENTITY;
        for i in 0..4 {
            for j in 0..4 {
                let o = (i * 4 + j) * 2;
                let v = ((be16(ram, a + o) as u32) << 16) | be16(ram, a + 32 + o) as u32;
                m[i][j] = v as i32 as f32 / 65536.0;
            }
        }
        let p = (w0 & 0xFF) ^ 1;
        let load = p & 2 != 0;
        if p & 4 != 0 {
            self.projection = if load { m } else { mul(&m, &self.projection) };
        } else {
            let top = *self.modelview.last().unwrap();
            let new = if load { m } else { mul(&m, &top) };
            if p & 1 != 0 && self.modelview.len() < 32 {
                self.modelview.push(new);
            } else {
                *self.modelview.last_mut().unwrap() = new;
            }
        }
    }

    fn load_vertices(&mut self, ram: &[u8], w0: u32, w1: u32) {
        let n = ((w0 >> 12) & 0xFF) as usize;
        let first = (((w0 >> 1) & 0x7F) as usize).saturating_sub(n);
        let mvp = mul(self.modelview.last().unwrap(), &self.projection);
        let base = self.addr(w1);
        for i in 0..n {
            let Some(slot) = self.vertices.get_mut(first + i) else { break };
            let a = base + i * 16;
            let p = [
                be16(ram, a) as i16 as f32,
                be16(ram, a + 2) as i16 as f32,
                be16(ram, a + 4) as i16 as f32,
                1.0,
            ];
            let t: [f32; 4] = std::array::from_fn(|j| (0..4).map(|k| p[k] * mvp[k][j]).sum());
            let c: [u8; 4] = be32(ram, a + 12).to_be_bytes();
            let color = if self.geometry & G_LIGHTING != 0 {
                // Aproximação: os bytes são a normal; usa uma luz fixa sobre a cor primitiva.
                let nrm = [c[0] as i8 as f32, c[1] as i8 as f32, c[2] as i8 as f32];
                let d = ((nrm[0] * 0.3 + nrm[1] * 0.5 + nrm[2] * 0.8) / 127.0).abs().min(1.0);
                let k = 0.3 + 0.7 * d;
                std::array::from_fn(|j| self.prim[j] as f32 * k)
            } else {
                std::array::from_fn(|j| c[j] as f32)
            };
            let tu = be16(ram, a + 8) as i16 as f32 / 32.0;
            let tv = be16(ram, a + 10) as i16 as f32 / 32.0;
            *slot = Vertex { x: t[0], y: t[1], z: t[2], w: t[3], color, tu, tv };
        }
    }

    fn put(&mut self, ram: &mut [u8], x: i32, y: i32, c: [f32; 3]) {
        if c[0] > 200.0 && c[1] < 60.0 && c[2] < 60.0 {
            self.red_by_src[self.src] += 1;
            self.red_by_tile[self.cur_tile] += 1;
        }
        let v = ((c[0] as u16 >> 3) << 11) | ((c[1] as u16 >> 3) << 6) | ((c[2] as u16 >> 3) << 1) | 1;
        let a = self.cimg + (y as usize * self.cimg_width + x as usize) * 2;
        if let Some(b) = ram.get_mut(a..a + 2) {
            b.copy_from_slice(&v.to_be_bytes());
        }
    }

    fn triangle(&mut self, ram: &mut [u8], w: u32) {
        if self.cimg_size != 2 {
            return;
        }
        let v: [Vertex; 3] =
            std::array::from_fn(|i| self.vertices[(((w >> (16 - 8 * i)) & 0xFF) / 2) as usize & 63]);
        if v.iter().any(|v| v.w <= 0.01) {
            return; // sem recorte no plano próximo ainda
        }
        let [sx, sy, cx, cy] = self.viewport;
        let p: [[f32; 3]; 3] =
            std::array::from_fn(|i| [cx + v[i].x / v[i].w * sx, cy - v[i].y / v[i].w * sy, v[i].z / v[i].w]);
        let edge = |a: [f32; 3], b: [f32; 3], x: f32, y: f32| (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        let area = edge(p[0], p[1], p[2][0], p[2][1]);
        // Na tela (y para baixo), a face da frente tem área negativa.
        if area == 0.0
            || (self.geometry & G_CULL_BACK != 0 && area > 0.0)
            || (self.geometry & G_CULL_FRONT != 0 && area < 0.0)
        {
            return;
        }
        self.triangles += 1;
        let tl = self.tiles[self.tex_tile];
        let textured = self.tex_on && tl.w > 0 && tl.h > 0;
        if textured {
            self.textured += 1;
        }
        let width = self.cimg_width.min(640) as i32;
        let x0 = p.iter().map(|p| p[0]).fold(f32::MAX, f32::min).max(self.scissor[0].max(0) as f32) as i32;
        let x1 = p.iter().map(|p| p[0]).fold(f32::MIN, f32::max).min(self.scissor[2].min(width) as f32).ceil() as i32;
        let y0 = p.iter().map(|p| p[1]).fold(f32::MAX, f32::min).max(self.scissor[1].max(0) as f32) as i32;
        let y1 = p.iter().map(|p| p[1]).fold(f32::MIN, f32::max).min(self.scissor[3].min(480) as f32).ceil() as i32;
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let l0 = edge(p[1], p[2], fx, fy) / area;
                let l1 = edge(p[2], p[0], fx, fy) / area;
                let l2 = 1.0 - l0 - l1;
                if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                    continue;
                }
                if self.geometry & G_ZBUFFER != 0 {
                    let z = l0 * p[0][2] + l1 * p[1][2] + l2 * p[2][2];
                    let d = &mut self.depth[y as usize * 640 + x as usize];
                    if z > *d {
                        continue;
                    }
                    *d = z;
                }
                let mut c: [f32; 3] = std::array::from_fn(|j| l0 * v[0].color[j] + l1 * v[1].color[j] + l2 * v[2].color[j]);
                if textured {
                    let tu = l0 * v[0].tu + l1 * v[1].tu + l2 * v[2].tu;
                    let tv = l0 * v[0].tv + l1 * v[1].tv + l2 * v[2].tv;
                    let u = (tu.floor() as i64).rem_euclid(tl.w as i64) as usize;
                    let vv = (tv.floor() as i64).rem_euclid(tl.h as i64) as usize;
                    let t = self.texel(tl, u, vv);
                    if t & 1 == 0 {
                        continue; // alfa zero: pixel transparente
                    }
                    let tex = [((t >> 11) & 31) as f32 * 8.0, ((t >> 6) & 31) as f32 * 8.0, ((t >> 1) & 31) as f32 * 8.0];
                    c = std::array::from_fn(|j| tex[j] * c[j] / 255.0);
                }
                self.src = if textured { 1 } else { 0 };
                self.cur_tile = self.tex_tile;
                self.put(ram, x, y, c);
                self.src = 0;
            }
        }
    }

    /// Retângulo texturizado (RGBA16, um tile): (xh,yh) a (xl,yl) em 10.2; s,t em 5.10.
    fn texrect(&mut self, ram: &mut [u8], w0: u32, w1: u32, w2: u32, w3: u32) {
        let tl = self.tiles[((w1 >> 24) & 7) as usize];
        if tl.w == 0 || tl.h == 0 || self.cimg_size != 2 {
            return;
        }
        let xh = ((w0 >> 12) & 0xFFF) as i32 >> 2;
        let yh = (w0 & 0xFFF) as i32 >> 2;
        let xl = ((w1 >> 12) & 0xFFF) as i32 >> 2;
        let yl = (w1 & 0xFFF) as i32 >> 2;
        // Sequência: E4 (dois words) + F1 (G_RDPHALF_2), cujo valor imediato em w3 = (s << 16) | t.
        // w2 é o próprio comando F1 e não carrega dados. dsdx/dtdy não vêm no comando: usa 1 texel/pixel.
        let _ = w2;
        let s0 = (w3 >> 16) as i16 as f32 / 32.0;
        let t0 = (w3 & 0xFFFF) as i16 as f32 / 32.0;
        let dsdx = 1.0f32;
        let dtdy = 1.0f32;
        let x0 = xh.max(self.scissor[0]);
        let y0 = yh.max(self.scissor[1]);
        let x1 = xl.min(self.scissor[2]).min(self.cimg_width as i32);
        let y1 = yl.min(self.scissor[3]).min(480);
        self.rects += 1;
        for y in y0..y1 {
            for x in x0..x1 {
                let u = s0 + (x - xh) as f32 * dsdx;
                let v = t0 + (y - yh) as f32 * dtdy;
                let ui = (u.floor() as i64).rem_euclid(tl.w as i64) as usize;
                let vi = (v.floor() as i64).rem_euclid(tl.h as i64) as usize;
                let t = self.texel(tl, ui, vi);
                if t & 1 == 0 {
                    continue;
                }
                let c = [((t >> 11) & 31) as f32 * 8.0, ((t >> 6) & 31) as f32 * 8.0, ((t >> 1) & 31) as f32 * 8.0];
                self.src = 2;
                self.put(ram, x, y, c);
                self.src = 0;
            }
        }
    }

    fn fill_rect(&mut self, ram: &mut [u8], w0: u32, w1: u32) {
        if self.cimg == self.zimg {
            self.depth.fill(f32::MAX); // limpeza do Z-buffer
            return;
        }
        // Só o modo "fill" (3) usa a cor de preenchimento; os outros dependem do combinador.
        if self.cycle_type != 3 || self.cimg_size != 2 {
            return;
        }
        self.rects += 1;
        let lrx = ((((w0 >> 12) & 0xFFF) >> 2) as i32 + 1).min(self.cimg_width as i32).min(self.scissor[2]);
        let lry = ((((w0 & 0xFFF) >> 2) as i32) + 1).min(self.scissor[3]).min(480);
        let ulx = ((((w1 >> 12) & 0xFFF) >> 2) as i32).max(self.scissor[0]);
        let uly = (((w1 & 0xFFF) >> 2) as i32).max(self.scissor[1]);
        for y in uly..lry {
            for x in ulx..lrx {
                let a = self.cimg + (y as usize * self.cimg_width + x as usize) * 2;
                let half = if x & 1 == 0 { (self.fill >> 16) as u16 } else { self.fill as u16 };
                if let Some(b) = ram.get_mut(a..a + 2) {
                    b.copy_from_slice(&half.to_be_bytes());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_rect_paints_color_image() {
        let mut ram = vec![0u8; 0x20000];
        let list: [(u32, u32); 6] = [
            (0xFF10_0000 | 319, 0x1000),      // SETCIMG 16 bits, 320 de largura
            (0xEF30_0000, 0),                 // modo fill
            (0xF700_0000, 0xF801_F801),       // vermelho
            (0xF600_0000 | (3 << 14) | (3 << 2), 0), // FILLRECT (0,0)-(3,3)
            (0xDF00_0000, 0),
            (0, 0),
        ];
        for (i, (a, b)) in list.iter().enumerate() {
            ram[i * 8..i * 8 + 4].copy_from_slice(&a.to_be_bytes());
            ram[i * 8 + 4..i * 8 + 8].copy_from_slice(&b.to_be_bytes());
        }
        let mut g = Gfx::new();
        g.run(&mut ram, 0);
        assert_eq!(be16(&ram, 0x1000), 0xF801);
        assert_eq!(be16(&ram, 0x1000 + 3 * 2 + 3 * 640), 0xF801);
        assert_eq!(be16(&ram, 0x1000 + 4 * 2), 0);
    }
}
